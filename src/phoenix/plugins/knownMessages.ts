/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { PhoenixMessage } from "../runtime";

const MAX_MESSAGES = 2000;

const messages = new Map<string, PhoenixMessage>();
let users = 0;

/** The last version of a message that arrived while a plugin with `remembersMessages` was on */
export const getKnownMessage = (id: string) => messages.get(id);

/** Messages are only remembered while a plugin that has this is on */
export const remembersMessages = {
    gateway: {
        messageCreate: {
            after(message: PhoenixMessage) {
                messages.set(message.id, message);
                if (messages.size > MAX_MESSAGES) messages.delete(messages.keys().next().value!);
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
