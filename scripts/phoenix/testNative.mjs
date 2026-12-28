/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { deepEqual } from "assert/strict";
import { execFile, spawn } from "child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "fs";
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

writeFileSync(settingsFile, JSON.stringify({ SilentTyping: true, NoReplyMention: true, Unindent: true, Unknown: 1 }));

const standIn = spawn(join(root, "native/phoenix/target/release/examples/stand_in.exe"), { env: { ...process.env, VENCORD_USER_DATA_DIR: data } });
const answers = createInterface(standIn.stdout)[Symbol.asyncIterator]();
standIn.stderr.pipe(process.stderr);

async function request(method, path, body = "") {
    standIn.stdin.write(`${method} ${path} ${body}\n`);
    return (await answers.next()).value ?? "the stand-in stopped";
}

const Typing = ["POST", "/channels/1/typing"];
const received = (method, path, body = "") => `${method} /api/v9${path} ${body}`.trim();
let checks = 0;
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

    // Requests to other servers, and ones with passwords, stay out of reach of plugins
    check(await request("POST", "example.com/api/v9/channels/1/typing"), "POST /api/v9/channels/1/typing");
    check(await request("POST", "/science", '{"password":"x"}'), received("POST", "/science", '{"password":"x"}'));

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

    check(readLog().match(/ (error|warn) .*/g), null);
    console.log(`${checks} native checks passed`);
} catch (e) {
    console.error(e);
    console.error(`--- vencord.log\n${readLog()}`);
    process.exitCode = 1;
} finally {
    standIn.kill();
    await sleep(300);
    rmSync(data, { recursive: true, force: true });
}
