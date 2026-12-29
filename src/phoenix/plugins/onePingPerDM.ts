/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { getCurrentUserId } from "../compat/discord";
import { definePhoenixPlugin, PhoenixMessage } from "../runtime";

const SUPPRESS_NOTIFICATIONS = 1 << 12;
const DM = 1;
const GROUP_DM = 3;
const STORED_USER = "OnePingPerDM_userId";

const settings = definePluginSettings({
    channelToAffect: {
        type: OptionType.SELECT,
        description: "Select the type of DM for the plugin to affect",
        options: [
            { label: "Both", value: "both_dms", default: true },
            { label: "User DMs", value: "user_dm" },
            { label: "Group DMs", value: "group_dm" }
        ]
    },
    allowMentions: {
        type: OptionType.BOOLEAN,
        description: "Receive audio pings for @mentions",
        default: false
    },
    allowEveryone: {
        type: OptionType.BOOLEAN,
        description: "Receive audio pings for @everyone and @here in group DMs",
        default: false
    }
});

/** The last message of each direct message that you haven't read */
const unread = new Map<string, string>();

function markRead(channelId: string, messageId: string) {
    const last = unread.get(channelId);
    if (last && BigInt(messageId) >= BigInt(last)) unread.delete(channelId);
}

/** The loader only knows who you are once you send a message, so remember it for the next time */
function getUserId() {
    const known = phoenix.storage.get<string>(STORED_USER);
    const current = getCurrentUserId();
    if (current && current !== known) phoenix.storage.set(STORED_USER, current);
    return current ?? known;
}

function isAffected({ guild_id, channel_type }: PhoenixMessage) {
    if (guild_id) return false;

    const { channelToAffect } = settings.store;
    return channelToAffect === "both_dms" || channel_type === (channelToAffect === "user_dm" ? DM : GROUP_DM);
}

/** Discord doesn't notify you of silent messages */
function silenceRepeated(message: PhoenixMessage) {
    const userId = getUserId();
    if (!userId || !isAffected(message)) return;

    const { id, channel_id, author, mentions, mention_everyone, flags } = message;
    if (author.id === userId) {
        unread.delete(channel_id);
        return;
    }

    const isRepeated = unread.has(channel_id);
    unread.set(channel_id, id);

    const { allowMentions, allowEveryone } = settings.store;
    if (!isRepeated || allowEveryone && mention_everyone || allowMentions && mentions?.some(user => user.id === userId)) return;

    return { ...message, flags: (flags ?? 0) | SUPPRESS_NOTIFICATIONS };
}

export default definePhoenixPlugin({
    name: "OnePingPerDM",
    description: "If unread messages are sent by a user in DMs multiple times, you'll only receive one audio ping. Read the messages to reset the limit",
    authors: [Devs.ProffDea],
    settings,

    gateway: {
        messageCreate: { before: silenceRepeated },
        // When you read them on another device
        messageAck: {
            after: ({ channel_id, message_id }: { channel_id: string; message_id: string; }) => markRead(channel_id, message_id)
        }
    },

    setup: () => [
        phoenix.discord.onRequest({ method: "POST", pathSuffix: "/ack" }, ({ path }) => {
            const match = /^\/channels\/(\d+)\/messages\/(\d+)\/ack/.exec(path);
            if (match) markRead(match[1], match[2]);
        }),
        phoenix.discord.onRequest({ method: "POST", pathSuffix: "/read-states/ack-bulk" }, ({ body }) => {
            // Large numbers would be rounded
            const { read_states = [] } = JSON.parse(body.replace(/:\s*(\d{16,})/g, ':"$1"'));
            for (const { channel_id, message_id } of read_states) markRead(String(channel_id), String(message_id));
        })
    ],

    stop: () => unread.clear()
});
