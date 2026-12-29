/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { deepEqual } from "assert/strict";
import { execFile, spawn } from "child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
import { createServer } from "net";
import { tmpdir } from "os";
import { join, resolve } from "path";
import { createInterface } from "readline";
import { setTimeout as sleep } from "timers/promises";
import { promisify } from "util";

// Loads Vencord into a program that stands in for Phoenix, and checks what its requests look like on the other side

const root = resolve(import.meta.dirname, "../..");
const data = mkdtempSync(join(tmpdir(), "vencord-phoenix-"));
const settingsFile = join(data, "settings.json");

const readSettings = () => JSON.parse(readFileSync(settingsFile, "utf-8"));
const readLog = () => readFileSync(join(data, "vencord.log"), "utf-8");

writeFileSync(settingsFile, JSON.stringify({ SilentTyping: true, NoReplyMention: true, Unindent: true, MessageLogger: true, AnonymiseFileNames: true, AnonymiseFileNames_method: "1", Unknown: 1 }));

// Like another version of Discord, which has the first connection for activities
const pipe = `vencord-test-${process.pid}-`;
let otherReceived = 0;
const otherDiscord = createServer(socket => socket.on("error", () => { }).on("data", data => { otherReceived += data.length; }));
await new Promise(done => otherDiscord.listen(`\\\\.\\pipe\\${pipe}0`, () => done(undefined)));

const standInFile = join(root, "native/phoenix/target/release/examples/stand_in.exe");
const standIn = spawn(standInFile, { env: { ...process.env, VENCORD_USER_DATA_DIR: data, VENCORD_DISCORD_PIPE: pipe } });
const answers = createInterface(standIn.stdout)[Symbol.asyncIterator]();
standIn.stderr.pipe(process.stderr);

async function request(method, path, body = "") {
    standIn.stdin.write(`${method} ${path} ${body}\n`);
    return (await answers.next()).value ?? "the stand-in stopped";
}

/** Unpacks an event in the stand-in and returns what Phoenix would see */
async function receive(bytes) {
    return Buffer.from(await request("EVENT", bytes.toString("hex")), "hex");
}

/** Encodes like Discord's other format, with integers for BigInts and atoms for symbols */
function etf(value) {
    const sized = (tag, size, ...parts) => {
        const head = Buffer.alloc(5);
        head.writeUInt8(tag);
        head.writeUInt32BE(size, 1);
        return Buffer.concat([head, ...parts]);
    };
    if (value === null) return etf(Symbol.for("nil"));
    if (typeof value === "symbol") {
        const name = Buffer.from(value.description ?? "");
        return Buffer.concat([Buffer.from([115, name.length]), name]);
    }
    if (typeof value === "number") return Buffer.from([97, value]);
    if (typeof value === "string") return sized(109, Buffer.byteLength(value), Buffer.from(value));
    if (typeof value === "bigint") {
        const digits = Buffer.alloc(8);
        digits.writeBigUInt64LE(value);
        return Buffer.concat([Buffer.from([110, 8, 0]), digits]);
    }
    if (Array.isArray(value)) return value.length ? sized(108, value.length, ...value.map(etf), Buffer.from([106])) : Buffer.from([106]);
    return sized(116, Object.keys(value).length, ...Object.keys(value).sort().flatMap(key => [etf(key), etf(value[key])]));
}

const Typing = ["POST", "/channels/1/typing"];
const received = (method, path, body = "") => `${method} /api/v9${path} ${body}`.trim();
let checks = 0;

/** Puts the stand-in where Discord would be, and checks that Vencord loads by itself each time it starts */
async function testBackground() {
    const home = join(data, "local");
    const env = { ...process.env, LOCALAPPDATA: home, VENCORD_USER_DATA_DIR: join(data, "background") };
    const discord = join(home, "Discord/phoenix-1.0.0/Discord.exe");
    const olderApp = join(home, "Discord/app-1.0.0/Discord.exe");
    mkdirSync(env.VENCORD_USER_DATA_DIR);
    writeFileSync(join(env.VENCORD_USER_DATA_DIR, "settings.json"), '{"SilentTyping":true}');
    for (const file of [discord, olderApp]) {
        mkdirSync(resolve(file, ".."), { recursive: true });
        copyFileSync(standInFile, file);
    }

    const background = spawn(join(root, "dist/phoenix/vencord-phoenix-settings.exe"), ["--background", "--quiet"], { env });
    const programs = [];
    try {
        for (const [file, expected] of [[discord, "blocked"], [discord, "blocked"], [olderApp, received(...Typing)]]) {
            const program = spawn(file, { env });
            programs.push(program);
            const lines = createInterface(program.stdout)[Symbol.asyncIterator]();
            let answer;
            for (let i = 0; i < 20 && answer !== "blocked"; i++) {
                await sleep(file === olderApp ? 200 : 500);
                program.stdin.write(`${Typing.join(" ")}\n`);
                answer = (await lines.next()).value;
            }
            check(answer, expected);
        }

        // It doesn't get loaded twice, which would run every plugin twice
        const launcher = join(root, "dist/phoenix/vencord-phoenix.exe");
        const { stdout } = await promisify(execFile)(launcher, ["--pid", String(programs[1].pid)], { env });
        check(stdout.trim(), "Vencord is running");
        const log = readFileSync(join(env.VENCORD_USER_DATA_DIR, "vencord.log"), "utf-8");
        check(log.match(/Ready/g)?.length, 1);
        // It doesn't search a version of Discord that it knows
        const searches = () => /after searching/.test(readFileSync(join(env.VENCORD_USER_DATA_DIR, "vencord.log"), "utf-8"));
        const found = join(env.VENCORD_USER_DATA_DIR, "found.json");
        check([searches(), Object.keys(JSON.parse(readFileSync(found, "utf-8"))).length], [false, 1]);

        // After a freeze or crash, Discord starts without Vencord until the pause ends
        for (const program of programs) program.kill();
        const pause = join(env.VENCORD_USER_DATA_DIR, "paused.txt");
        const waitFor = async (condition, seconds) => {
            for (let i = 0; i < seconds * 5 && !condition(); i++) await sleep(200);
            return condition();
        };
        const start = async () => {
            const program = spawn(discord, { env });
            programs.push(program);
            const lines = createInterface(program.stdout)[Symbol.asyncIterator]();
            const type = async () => {
                program.stdin.write(`${Typing.join(" ")}\n`);
                return (await lines.next()).value;
            };
            const isLoaded = async seconds => {
                for (let i = 0; i < seconds * 2; i++) {
                    if (await type() === "blocked") return true;
                    await sleep(500);
                }
                return false;
            };
            return { program, isLoaded };
        };
        await sleep(2500);
        check(existsSync(pause), false);

        const frozen = await start();
        check(await frozen.isLoaded(10), true);
        frozen.program.stdin.write("FREEZE\n");
        await sleep(8000);
        check(existsSync(pause), false);
        frozen.program.kill();
        check(await waitFor(() => existsSync(pause), 5), true);
        check(readFileSync(pause, "utf-8"), "Discord stopped responding while Vencord was loaded.");
        check(readFileSync(join(env.VENCORD_USER_DATA_DIR, "vencord-problem.log"), "utf-8").includes("Ready"), true);
        check(existsSync(found), false);

        const later = await start();
        check(await later.isLoaded(4), false);
        rmSync(pause);
        check(await later.isLoaded(10), true);
        later.program.stdin.write("CRASH\n");
        check(await waitFor(() => existsSync(pause), 5), true);
        check(readFileSync(pause, "utf-8"), "Discord crashed while Vencord was loaded.");

        // A second one leaves the work to the first
        const second = spawn(join(root, "dist/phoenix/vencord-phoenix-settings.exe"), ["--background", "--quiet"], { env });
        check(await new Promise(done => second.on("exit", done)), 0);
        check(background.exitCode, null);
    } finally {
        for (const program of [background, ...programs]) program.kill();
    }
}
/** @type {(actual: unknown, expected: unknown) => void} */
const check = (actual, expected) => {
    deepEqual(actual, expected);
    checks++;
};

try {
    check(await request(...Typing), received(...Typing));

    const { stdout } = await promisify(execFile)(join(root, "dist/phoenix/vencord-phoenix.exe"), ["--pid", String(standIn.pid)]);
    check(stdout.trim(), "Vencord is running");

    // Blocked, changed and unchanged requests
    check(await request(...Typing), "blocked");
    check(readLog().includes("Requests to Discord reach Vencord"), true);
    check(await request("POST", "/science", '{"events":[{"type":"app_opened"}]}'), "blocked");
    check(await request("GET", "/users/@me?a=1"), received("GET", "/users/@me?a=1"));

    const code = body => JSON.stringify({ content: body, nonce: 1 }).replace('"nonce":1', '"nonce":1234567890123456789');
    check(
        await request("POST", "/channels/1/messages", code("```js\n    a\n      é\n```")),
        received("POST", "/channels/1/messages", code("```js\na\n  é\n```"))
    );
    const reply = { message_reference: { message_id: "2" }, content: "hi" };
    check(
        await request("POST", "/channels/1/messages", JSON.stringify(reply)),
        received("POST", "/channels/1/messages", JSON.stringify({ ...reply, allowed_mentions: { parse: ["users", "roles", "everyone"], replied_user: false } }))
    );
    const attachments = [{ id: "0", filename: "é.png", uploaded_filename: "a/b.png" }];
    check(
        await request("POST", "/channels/1/messages", JSON.stringify({ attachments })),
        received("POST", "/channels/1/messages", JSON.stringify({ attachments: [{ ...attachments[0], filename: "image.png" }] }))
    );

    // Requests to other servers, and ones with passwords, stay out of reach of plugins
    check(await request("POST", "example.com/api/v9/channels/1/typing"), "POST /api/v9/channels/1/typing");
    check(await request("POST", "/science", '{"password":"x"}'), received("POST", "/science", '{"password":"x"}'));

    // Events, in both formats that Discord can send them in
    let sequence = 0;
    const formats = {
        JSON: { id: number => String(number), type: name => name, encode: event => Buffer.from(JSON.stringify(event)), decode: bytes => JSON.parse(bytes.toString()) },
        ETF: { id: number => number, type: Symbol.for, encode: event => Buffer.concat([Buffer.from([131]), etf(event)]), decode: bytes => bytes }
    };
    for (const [name, { id, type, encode, decode }] of Object.entries(formats)) {
        const [channel_id, first, second] = ["111111111111111111", `22222222222222222${name.length}`, `33333333333333333${name.length}`].map(text => id(BigInt(text)));
        const event = (t, d) => ({ op: 0, s: ++sequence, t: type(t), d });
        const message = (messageId, content, extra = {}) =>
            ({ id: messageId, channel_id, content, author: { id: id(444444444444444444n), username: "é" }, embeds: [], tts: null, ...extra });
        const checkEvent = async (sent, expected = sent) =>
            check(decode(await receive(encode(sent))), decode(encode({ ...sent, ...expected })));

        await checkEvent(event("MESSAGE_CREATE", message(first, "hello")));
        await checkEvent(
            event("MESSAGE_UPDATE", message(first, "bye")),
            { d: message(first, "-# hello (edited)\nbye") }
        );
        await checkEvent(
            event("MESSAGE_DELETE", { id: first, channel_id }),
            { t: type("MESSAGE_UPDATE"), d: message(first, "-# hello (edited)\nbye\n-# (deleted)") }
        );

        // New messages can be changed too
        const indented = message(id(555555555555555555n), "```\n  é\n```", { nonce: id(666666666666666666n) });
        await checkEvent(event("MESSAGE_CREATE", indented), { d: { ...indented, content: "```\né\n```" } });

        // Much larger than the event it replaces
        await checkEvent(event("MESSAGE_CREATE", message(second, "x".repeat(100_000))));
        await checkEvent(
            event("MESSAGE_DELETE", { id: second, channel_id }),
            { t: type("MESSAGE_UPDATE"), d: message(second, `${"x".repeat(100_000)}\n-# (deleted)`) }
        );

        // Unknown messages, bots, bulk deletes and other events stay as they are
        await checkEvent(event("MESSAGE_DELETE", { id: channel_id, channel_id }));
        await checkEvent(event("MESSAGE_CREATE", message(channel_id, "beep", { author: { id: channel_id, username: "bot", bot: name === "JSON" || Symbol.for("true") } })));
        await checkEvent(event("MESSAGE_DELETE", { id: channel_id, channel_id }));
        await checkEvent(event("MESSAGE_DELETE_BULK", { ids: [first, second], channel_id }));
        await checkEvent(event("READY", { content: "MESSAGE_DELETE" }));
    }
    for (const broken of ['{"t":"MESSAGE_DELETE","d":{', '{"t":"MESSAGE_DELETE"}', '{"t":"MESSAGE_DELETE","d":null}']) {
        check((await receive(Buffer.from(broken))).toString(), broken);
    }

    // The log would end up in the text box when you edit your own message, so those only get a mark when deleted
    const own = { id: "5", channel_id: "1", content: "mine", nonce: "1234567890123456789", author: { id: "9", username: "me" } };
    const ownEvent = (t, d) => Buffer.from(JSON.stringify({ t, s: 1, op: 0, d }));
    await request("POST", "/channels/1/messages", '{"content":"mine","nonce":"1234567890123456789"}');
    await receive(ownEvent("MESSAGE_CREATE", own));
    check(JSON.parse((await receive(ownEvent("MESSAGE_UPDATE", { ...own, content: "new" }))).toString()).d.content, "new");
    check(JSON.parse((await receive(ownEvent("MESSAGE_DELETE", { id: "5", channel_id: "1" }))).toString()).d.content, "new\n-# (deleted)");

    // Many requests at once, with bodies that Phoenix has to free again
    for (let i = 0; i < 300; i++) {
        check((await request("POST", "/channels/1/messages", code(`\`\`\`\n  ${"x".repeat(i * 20)}\n\`\`\``))).includes("  x"), false);
    }

    // Settings apply when the file is saved
    check(readSettings().Unknown, 1);
    check(readSettings().NoTrack_disableAnalytics, true);
    writeFileSync(settingsFile, JSON.stringify({ ...readSettings(), SilentTyping: false }));
    await sleep(2500);
    check(await request(...Typing), received(...Typing));

    // Activities go to the Discord that Vencord is in
    const save = changes => writeFileSync(settingsFile, JSON.stringify({ ...readSettings(), ...changes }));
    const waitForActivity = async (connections, activity) => {
        const expected = `${connections} ${JSON.stringify(activity)}`;
        let answer;
        for (let i = 0; i < 60 && answer !== expected; i++) {
            await sleep(250);
            answer = await request("ACTIVITY", "");
        }
        check(answer, expected);
    };
    check(await request("ACTIVITY", ""), "0 null");
    save({ CustomRPC: true, CustomRPC_appID: "123456789012345678", CustomRPC_state: "é" });
    await waitForActivity(1, { state: "é\u200B", type: 0 });
    save({ CustomRPC_state: "Second" });
    await waitForActivity(1, { state: "Second", type: 0 });
    // It comes back after the connection was lost, for example because you switched accounts
    standIn.stdin.write("DISCONNECT\n");
    await waitForActivity(2, { state: "Second", type: 0 });
    // Discord explains why it doesn't show something
    save({ CustomRPC_state: "wrong" });
    await waitForActivity(2, null);
    check(readLog().includes("[CustomRPC] Discord doesn't show this activity: wrong state"), true);
    save({ CustomRPC_state: "Third" });
    await waitForActivity(3, { state: "Third", type: 0 });
    save({ CustomRPC: false });
    await waitForActivity(3, null);
    check(otherReceived, 0);

    // The stand-in has no interface or timers to add Vencord to
    const problems = readLog().match(/ (error|warn) .*/g) ?? [];
    check(problems.filter(line => !/Vencord is not in Discord's settings|this activity: wrong state|Plugins can't use (message (buttons|history)|timers|counts|folders|translations)/.test(line)), []);
    await testBackground();
    console.log(`${checks} native checks passed`);
} catch (e) {
    console.error(e);
    console.error(`--- vencord.log\n${readLog()}`);
    process.exitCode = 1;
} finally {
    standIn.kill();
    otherDiscord.close();
    await sleep(300);
    rmSync(data, { recursive: true, force: true });
}
