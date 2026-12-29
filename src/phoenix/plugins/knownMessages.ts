/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { LoadedMessages, PhoenixMessage } from "../runtime";

const MAX_MESSAGES = 2000;

const messages = new Map<string, PhoenixMessage>();
let users = 0;

function remember(message: PhoenixMessage) {
    // Puts it last, so that it isn't forgotten first
    messages.delete(message.id);
    messages.set(message.id, message);
    if (messages.size > MAX_MESSAGES) messages.delete(messages.keys().next().value!);
}

/** The last version of a message that arrived or was downloaded while a plugin with `remembersMessages` was on */
export const getKnownMessage = (id: string) => messages.get(id);

/** Messages are only remembered while a plugin that has this is on */
export const remembersMessages = {
    gateway: {
        messageCreate: { after: remember },
        messagesLoaded: {
            after(loaded: LoadedMessages) {
                for (const message of loaded.messages) remember(message);
            }
        },
        messageUpdate: {
            after(message: PhoenixMessage) {
                const known = messages.get(message.id);
                if (known) messages.set(message.id, { ...known, ...message });
            }
        }
    },
    start() { users++; },
    stop() {
        if (--users === 0) messages.clear();
    }
};
