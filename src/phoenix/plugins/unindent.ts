/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { MessageObject } from "@api/MessageEvents";
import unindent from "@plugins/unindent";

import { definePhoenixPlugin, PhoenixMessage } from "../runtime";

/** Without access to how messages are drawn, the ones you receive are changed before Phoenix sees them */
function before(message: PhoenixMessage) {
    if (typeof message.content !== "string" || !message.content.includes("```")) return;

    const changed = { content: message.content } as MessageObject;
    unindent.unindentMsg(changed);
    if (changed.content !== message.content) return { ...message, content: changed.content };
}

export default definePhoenixPlugin({
    ...unindent,
    ...phoenix.gateway.messageCreate && { gateway: { messageCreate: { before }, messageUpdate: { before } } }
});
