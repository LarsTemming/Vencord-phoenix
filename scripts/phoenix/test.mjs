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
function testHost() {
    const replies = [];
    const settings = { DisableCallIdle: true, NoPendingCount: true, NoPendingCount_hideMessageRequestsCount: false, PlainFolderIcon: true, ViewRaw: true, SilentMessageToggle: true };
    const held = {};
    const hidden = {};
    const native = {
        ...Object.fromEntries(["log", "subscribe", "saveSettings", "saveStorage"].map(name => [name, () => { }])),
        fetch: () => { },
        holdTimer: (timer, isHeld) => { held[timer] = isHeld; },
        hideCount: (count, isHidden) => { hidden[count] = isHidden; },
        usePlainFolders: isPlain => { hidden.folders = isPlain; },
        reply: (...reply) => replies.push(reply)
    };
    const host = createContext({ __native: native, __settings: JSON.stringify(settings), __storage: "", __hasEvents: true, __hasMenus: true, __hasTimers: true, __hasCounts: true, __hasFolders: true });
    for (const file of ["../../native/phoenix/src/host.js", "../../dist/phoenix/vencord.js"]) {
        runInContext(readFileSync(resolve(import.meta.dirname, file), "utf-8"), host, { filename: file });
    }

    deepEqual([held, hidden], [{ dmCall: true, guildAfk: true }, { friendRequests: true, folders: true }]);
    host.__host.reloadSettings(JSON.stringify({ ...settings, DisableCallIdle: false, NoPendingCount: false, PlainFolderIcon: false }));
    deepEqual([held, hidden], [{ dmCall: false, guildAfk: false }, { friendRequests: false, folders: false }]);

    const message = { id: "2", channel_id: "1", content: "hi", author: { id: "5", username: "someone" } };
    host.__host.event(1, "MESSAGE_CREATE", JSON.stringify(message));
    host.__host.menu(2, "2");
    host.__host.menu(3, "3");
    const copies = [["Copy Raw Content", "hi"], ["Copy Message JSON", JSON.stringify(message, null, 4)]];
    deepEqual(replies, [[1, "send", undefined], [2, "replace", JSON.stringify(copies)], [3, "replace", "[]"]]);

    host.__host.request(4, "POST", "/channels/1/messages", '{"content":"hi"}');
    return new Promise(done => setImmediate(done)).then(() => {
        deepEqual(replies.at(-1), [4, "replace", '{"content":"hi","flags":4096}']);
    });
}

try {
    await testHost();
} catch (e) {
    failures.push(`the loader's host.js: ${e instanceof Error ? e.message : e}`);
}

for (const failure of failures) console.error(`✗ ${failure}`);
console.log(`${total + 1 - failures.length} of ${total + 1} Phoenix scenarios passed`);

process.exitCode = failures.length ? 1 : 0;
