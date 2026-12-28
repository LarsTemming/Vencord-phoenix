/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { Devs } from "@utils/constants";

import { definePhoenixPlugin, PhoenixMessage } from "../runtime";

async function viewRaw(message?: PhoenixMessage) {
    if (!message) {
        phoenix.ui.toast("Phoenix has not cached this message");
        return;
    }

    const json = JSON.stringify(message, null, 4);
    const choice = await phoenix.ui.showSheet({
        title: "View Raw",
        text: json,
        monospace: true,
        highlight: true,
        options: ["Copy Content", "Copy Message JSON"]
    });

    if (choice === 0) phoenix.ui.copy(message.content);
    if (choice === 1) phoenix.ui.copy(json);
}

export default definePhoenixPlugin({
    name: "ViewRaw",
    description: "Copy and view the raw content/data of any message",
    authors: [Devs.KingFish, Devs.Ven, Devs.rad, Devs.ImLvna],

    setup: () => [
        phoenix.ui.addMessageAction({
            label: "View Raw",
            onPress: ctx => { viewRaw(ctx.message); }
        })
    ]
});
