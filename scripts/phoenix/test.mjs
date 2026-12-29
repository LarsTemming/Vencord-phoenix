/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { deepEqual } from "assert/strict";
import { readFileSync } from "fs";
import { resolve } from "path";
import { createContext, runInContext } from "vm";

// A new context only has the ECMAScript standard library, like the QuickJS engine that runs plugins in Phoenix
const context = createContext({});

for (const file of ["mockRuntime.js", "../../dist/phoenix/vencord.js", "scenarios.js"]) {
    const path = resolve(import.meta.dirname, file);
    runInContext(readFileSync(path, "utf-8"), context, { filename: path });
}

const { total, failures } = JSON.parse(await runInContext("runScenarios()", context));

/** Runs the build in the loader's own `host.js`, to see what it does without the parts it can't reach */
async function testHost() {
    const replies = [];
    const settings = { DisableCallIdle: true, NoPendingCount: true, NoPendingCount_hideMessageRequestsCount: false, PlainFolderIcon: true, CustomRPC: true, CustomRPC_appID: "123456789012345678", CustomRPC_state: "Hi", ViewRaw: true, SilentMessageToggle: true, Translate: true, OnePingPerDM: true, ShowAllMessageButtons: true, CopyFileContents: true };
    const held = {};
    const hidden = {};
    const fetched = [];
    const translated = [];
    const activities = [];
    const copied = [];
    const errors = [];
    const sleeping = [];
    const native = {
        ...Object.fromEntries(["subscribe", "saveSettings", "saveStorage"].map(name => [name, () => { }])),
        log: (level, text) => { if (level === "error") errors.push(text); },
        fetch: (id, url) => fetched.push([id, url]),
        sleep: id => sleeping.push(id),
        setActivity: (...activity) => activities.push(activity),
        showAllButtons: isOn => { hidden.buttons = isOn; },
        finishCopy: (...result) => copied.push(result),
        setTranslating: isOn => { hidden.translating = isOn; },
        finishTranslation: (...result) => translated.push(result),
        holdTimer: (timer, isHeld) => { held[timer] = isHeld; },
        hideCount: (count, isHidden) => { hidden[count] = isHidden; },
        usePlainFolders: isPlain => { hidden.folders = isPlain; },
        reply: (...reply) => replies.push(reply)
    };
    const host = createContext({ __native: native, __settings: JSON.stringify(settings), __storage: "", __hasEvents: true, __hasHistory: true, __hasButtons: true, __hasShiftButtons: true, __hasTimers: true, __hasCounts: true, __hasFolders: true, __hasTranslator: true });
    for (const file of ["../../native/phoenix/src/host.js", "../../dist/phoenix/vencord.js"]) {
        runInContext(readFileSync(resolve(import.meta.dirname, file), "utf-8"), host, { filename: file });
    }

    deepEqual([held, hidden], [{ dmCall: true, guildAfk: true }, { friendRequests: true, folders: true, buttons: true, translating: true }]);
    host.__host.reloadSettings(JSON.stringify({ ...settings, DisableCallIdle: false, NoPendingCount: false, PlainFolderIcon: false, ShowAllMessageButtons: false }));
    deepEqual([held, hidden], [{ dmCall: false, guildAfk: false }, { friendRequests: false, folders: false, buttons: false, translating: true }]);

    host.__host.settle(sleeping[0], "{}");
    await new Promise(done => setImmediate(done));
    host.__host.reloadSettings(JSON.stringify({ ...settings, CustomRPC: false, DisableCallIdle: false, NoPendingCount: false, PlainFolderIcon: false }));
    deepEqual(activities, [["CustomRPC", "123456789012345678", '{"type":0,"state":"Hi"}'], ["CustomRPC", "", undefined]]);

    const message = { id: "2", channel_id: "1", content: "hi", author: { id: "5", username: "someone" } };
    host.__host.event(1, "MESSAGE_CREATE", JSON.stringify(message));
    host.__host.buttons(2, "2");
    host.__host.buttons(3, "3");
    const copies = [["Copy Raw Content", "Text"], ["Copy Message JSON", "AngleBrackets"]];
    deepEqual(replies, [[1, "send", undefined], [2, "replace", JSON.stringify(copies)], [3, "replace", "[]"]]);

    const wait = () => new Promise(done => setImmediate(done));
    host.__host.copy("2", "Copy Raw Content");
    await wait();
    deepEqual(copied, [["2", "Copy Raw Content", "hi"]]);
    // It's not there for a message that Vencord doesn't know
    host.__host.copy("3", "Copy Raw Content");
    await wait();
    deepEqual([copied.length, errors.length], [1, 1]);

    const old = { ...message, id: "8", content: "old" };
    host.__host.event(20, "MESSAGES_LOADED", JSON.stringify({ messages: [old] }));
    deepEqual(replies.at(-1), [20, "send", undefined]);
    host.__host.buttons(21, "8");
    deepEqual(JSON.parse(`${replies.at(-1)?.[2]}`).map(([label]) => label), ["Copy Raw Content", "Copy Message JSON"]);

    const file = { url: "https://cdn.discordapp.com/a.txt", filename: "a.txt", size: 2 };
    host.__host.event(1, "MESSAGE_CREATE", JSON.stringify({ ...message, id: "4", attachments: [file] }));
    replies.pop();
    host.__host.copy("4", "Copy File Contents");
    await wait();
    deepEqual([fetched.at(-1)[1], copied.length], [file.url, 1]);
    host.__host.settle(fetched.at(-1)[0], JSON.stringify({ status: 200, text: "\uFEFFhé" }));
    await wait();
    deepEqual(copied.at(-1), ["4", "Copy File Contents", "hé"]);

    host.__host.request(4, "POST", "/channels/1/messages", '{"content":"hi"}');
    await wait();
    deepEqual(replies.at(-1), [4, "replace", '{"content":"hi","flags":4096}']);

    host.__host.translate(5, "hi", "nl");
    await wait();
    const [id, url] = fetched.at(-1);
    deepEqual([new URL(url).searchParams.get("query.text"), new URL(url).searchParams.get("query.targetLanguage"), translated], ["hi", "nl", []]);
    host.__host.settle(id, JSON.stringify({ status: 200, text: '{"translation":"hallo"}' }));
    await wait();
    deepEqual(translated, [[5, "hallo"]]);
    host.__host.reloadSettings(JSON.stringify({ ...settings, Translate: false }));
    deepEqual(hidden.translating, false);
    // Nothing translates anymore, but Phoenix still waits for an answer
    host.__host.translate(6, "hi", "nl");
    await wait();
    deepEqual(translated.at(-1), [6, "hi"]);

    // The loader finds out who you are from the first message you send
    host.__host.request(7, "POST", "/channels/9/messages", '{"content":"hi","nonce":1234567890123456789}');
    const receive = (reply, id, extra) => {
        host.__host.event(reply, "MESSAGE_CREATE", JSON.stringify({ ...message, id, channel_id: "9", ...extra }));
        return replies.at(-1)[1];
    };
    deepEqual([receive(8, "11"), receive(9, "12")], ["send", "send"]);
    deepEqual(receive(10, "13", { nonce: "1234567890123456789", author: { id: "7", username: "me" } }), "send");
    deepEqual([receive(11, "14"), receive(12, "15")], ["send", "replace"]);
    deepEqual(JSON.parse(String(replies.at(-1)?.[2])).d.flags, 4096);
    host.__host.event(13, "MESSAGE_ACK", '{"channel_id":"9","message_id":"15"}');
    deepEqual([receive(14, "16"), receive(15, "17")], ["send", "replace"]);
}

try {
    await testHost();
} catch (e) {
    failures.push(`the loader's host.js: ${e instanceof Error ? e.message : e}`);
}

for (const failure of failures) console.error(`✗ ${failure}`);
console.log(`${total + 1 - failures.length} of ${total + 1} Phoenix scenarios passed`);

process.exitCode = failures.length ? 1 : 0;
