/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { definePhoenixPlugin, LoadedMessages, PhoenixEmbed, PhoenixMessage } from "../runtime";
import { addsEmbeds } from "./addedEmbeds";
import { changesEach } from "./history";
import { getKnownMessage, remembersMessages } from "./knownMessages";
import { getAvatarUrl, getImage } from "./messageMedia";

const MAX_EMBEDS = 5;
const EPHEMERAL = 1 << 6;

const messageLinkRegex = /(?<!<)https?:\/\/(?:\w+\.)?discord(?:app)?\.com\/channels\/(?:\d{17,20}|@me)\/(\d{17,20})\/(\d{17,20})/g;

const settings = definePluginSettings({
    listMode: {
        description: "Whether to use ID list as blacklist or whitelist",
        type: OptionType.SELECT,
        options: [
            {
                label: "Blacklist",
                value: "blacklist",
                default: true
            },
            {
                label: "Whitelist",
                value: "whitelist"
            }
        ]
    },
    idList: {
        displayName: "ID List",
        description: "Guild/channel/user IDs to blacklist or whitelist (separate with comma)",
        type: OptionType.STRING,
        default: "",
        multiline: true
    }
});

/** They are still known, but should not come back when someone links them */
const deleted = new Set<string>();

function describe({ content, attachments, embeds }: PhoenixMessage) {
    if (content) return content;

    const count = (items: unknown[] | undefined, name: string) => items?.length ? [`${items.length} ${name}${items.length === 1 ? "" : "s"}`] : [];
    const parts = [...count(attachments, "attachment"), ...count(embeds, "embed")];
    return parts.length ? `[no content, ${parts.join(" and ")}]` : "[no content]";
}

function getPreview(message: PhoenixMessage): PhoenixEmbed {
    const { author, guild_id, channel_id, timestamp } = message;
    const image = getImage(message);
    const avatar = getAvatarUrl(author, 128);

    return {
        type: "rich",
        author: { name: author.global_name || author.username, ...avatar && { icon_url: avatar, proxy_icon_url: avatar } },
        description: describe(message) + (guild_id ? `\n-# <#${channel_id}>` : ""),
        ...timestamp && { timestamp },
        ...image && { image }
    };
}

function getPreviews({ content, author }: PhoenixMessage) {
    const { listMode, idList } = settings.store;
    const listed = idList.split(/[\s,]+/);

    const links = new Map([...content.matchAll(messageLinkRegex)].map(([, channelId, messageId]) => [messageId, channelId]));
    return [...links].flatMap(([messageId, channelId]) => {
        const linked = getKnownMessage(messageId);
        if (!linked || linked.channel_id !== channelId || deleted.has(messageId) || (linked.flags ?? 0) & EPHEMERAL) return [];

        const isListed = [linked.guild_id, channelId, author.id].some(id => id && listed.includes(id));
        return isListed === (listMode === "whitelist") ? [getPreview(linked)] : [];
    }).slice(0, MAX_EMBEDS);
}

const { before, clear } = addsEmbeds((message, previous) =>
    typeof message.content === "string" && message.author ? getPreviews(message) : previous
);

export default definePhoenixPlugin({
    name: "MessageLinkEmbeds",
    description: "Adds a preview to messages that link another message, if Discord has loaded that one",
    authors: [Devs.TheSun, Devs.Ven, Devs.RyanCaoDev],
    settings,
    start: remembersMessages.start,
    gateway: {
        messageCreate: { before, ...remembersMessages.gateway.messageCreate },
        messageUpdate: { before, ...remembersMessages.gateway.messageUpdate },
        messagesLoaded: {
            before(loaded: LoadedMessages) {
                // They can link each other
                remembersMessages.gateway.messagesLoaded.after(loaded);
                return changesEach(before)(loaded);
            }
        },
        messageDelete: {
            after({ id }: { id: string; }) {
                if (getKnownMessage(id)) deleted.add(id);
            }
        },
        messageDeleteBulk: {
            after({ ids }: { ids: string[]; }) {
                for (const id of ids) if (getKnownMessage(id)) deleted.add(id);
            }
        }
    },
    stop() {
        remembersMessages.stop();
        deleted.clear();
        clear();
    }
});
