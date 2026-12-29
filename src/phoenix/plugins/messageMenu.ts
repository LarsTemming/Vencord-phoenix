/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { Devs } from "@utils/constants";

import { definePhoenixPlugin, PhoenixMessage } from "../runtime";

// Plugins that add something to copy to the menu of a message

const MAX_MESSAGES = 2000;
const IS_VOICE_MESSAGE = 1 << 13;

const messages = new Map<string, PhoenixMessage>();
let users = 0;

/** Messages are only remembered while one of these plugins is on */
const remembersMessages = {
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

const addCopy = (label: string, getText: (message: PhoenixMessage) => string | undefined) =>
    phoenix.menus!.addMessageCopy({
        label,
        text(messageId) {
            const message = messages.get(messageId);
            return message && getText(message);
        }
    });

export const viewRaw = definePhoenixPlugin({
    name: "ViewRaw",
    description: "Copy the raw content/data of messages that arrived while Discord was open, from Vencord in their menu",
    authors: [Devs.KingFish, Devs.Ven, Devs.rad, Devs.ImLvna],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Raw Content", message => message.content || undefined),
        addCopy("Copy Message JSON", message => JSON.stringify(message, null, 4))
    ]
});

export const copyUserURLs = definePhoenixPlugin({
    name: "CopyUserURLs",
    description: "Adds a 'Copy User URL' option to Vencord in the menu of messages that arrived while Discord was open",
    authors: [Devs.castdrian],
    ...remembersMessages,
    // Webhooks have no profile
    setup: () => [addCopy("Copy User URL", ({ author, webhook_id }) => webhook_id ? undefined : `<https://discord.com/users/${author.id}>`)]
});

export const viewIcons = definePhoenixPlugin({
    name: "ViewIcons",
    description: "Adds a 'Copy Avatar URL' option to Vencord in the menu of messages that arrived while Discord was open",
    authors: [Devs.Ven, Devs.TheKodeToad, Devs.Nuckyz, Devs.nyx],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Avatar URL", ({ author: { id, avatar } }) => {
            if (!avatar) return;
            const format = avatar.startsWith("a_") ? "gif" : "png";
            return `https://cdn.discordapp.com/avatars/${id}/${avatar}.${format}?size=4096`;
        })
    ]
});

export const copyEmojiMarkdown = definePhoenixPlugin({
    name: "CopyEmojiMarkdown",
    description: "Adds a 'Copy Emoji Markdown' option to Vencord in the menu of messages with custom emojis that arrived while Discord was open",
    authors: [Devs.HappyEnderman, Devs.Vishnya],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Emoji Markdown", ({ content }) => {
            const emojis = content.match(/<a?:\w+:\d+>/g);
            return emojis ? [...new Set(emojis)].join(" ") : undefined;
        })
    ]
});

export const voiceDownload = definePhoenixPlugin({
    name: "VoiceDownload",
    description: "Adds a 'Copy Voice Message URL' option to Vencord in the menu of voice messages that arrived while Discord was open. Open it in a browser to download the message",
    authors: [Devs.puv],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Voice Message URL", ({ flags, attachments }) =>
            (flags ?? 0) & IS_VOICE_MESSAGE ? attachments?.[0]?.url : undefined
        )
    ]
});
