/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { getCurrentUserId } from "../compat/discord";
import { definePhoenixPlugin, PhoenixMessage, Remover } from "../runtime";

const RED = 0xFFF23F43;
const GREY = 0xFF949BA4;
const EPHEMERAL = 1 << 6;
const MAX_MESSAGES = 5000;

const settings = definePluginSettings({
    logDeletes: {
        type: OptionType.BOOLEAN,
        description: "Whether to log deleted messages",
        default: true
    },
    logEdits: {
        type: OptionType.BOOLEAN,
        description: "Whether to log edited messages",
        default: true
    },
    ignoreBots: {
        type: OptionType.BOOLEAN,
        description: "Whether to ignore messages by bots",
        default: true
    },
    ignoreSelf: {
        type: OptionType.BOOLEAN,
        description: "Whether to ignore messages by yourself",
        default: false
    },
    ignoreUsers: {
        type: OptionType.STRING,
        description: "Comma-separated list of user IDs to ignore",
        default: "",
        multiline: true
    },
    ignoreChannels: {
        type: OptionType.STRING,
        description: "Comma-separated list of channel IDs to ignore",
        default: "",
        multiline: true
    },
    ignoreGuilds: {
        type: OptionType.STRING,
        description: "Comma-separated list of guild IDs to ignore",
        default: "",
        multiline: true
    }
});

interface LoggedMessage {
    content: string;
    authorId: string;
    isBot: boolean;
    isEphemeral: boolean;
    edits: string[];
    deleted: boolean;
}

interface DeleteEvent {
    channel_id: string;
    guild_id?: string;
}

const messages = new Map<string, LoggedMessage>();
let accessory: Remover | undefined;

function remember(message: PhoenixMessage) {
    const known = messages.get(message.id);
    if (known) return known;

    const logged: LoggedMessage = {
        content: message.content,
        authorId: message.author.id,
        isBot: !!message.author.bot,
        isEphemeral: ((message.flags ?? 0) & EPHEMERAL) !== 0,
        edits: [],
        deleted: false
    };
    messages.set(message.id, logged);
    if (messages.size > MAX_MESSAGES) messages.delete(messages.keys().next().value!);

    return logged;
}

function shouldIgnore(message: LoggedMessage, channelId: string, guildId?: string) {
    const { ignoreBots, ignoreSelf, ignoreUsers, ignoreChannels, ignoreGuilds } = settings.store;

    return message.isEphemeral
        || ignoreBots && message.isBot
        || ignoreSelf && message.authorId === getCurrentUserId()
        || ignoreUsers.includes(message.authorId)
        || ignoreChannels.includes(channelId)
        || !!guildId && ignoreGuilds.includes(guildId);
}

/** Marks a message as deleted and returns whether Phoenix should keep showing it */
function keepDeleted(id: string, { channel_id, guild_id }: DeleteEvent) {
    const message = messages.get(id);
    if (!message || !settings.store.logDeletes || shouldIgnore(message, channel_id, guild_id)) return false;

    message.deleted = true;
    accessory?.update?.(id);
    return true;
}

export default definePhoenixPlugin({
    name: "MessageLogger",
    description: "Temporarily logs deleted and edited messages.",
    authors: [Devs.rushii, Devs.Ven, Devs.AutumnVN, Devs.Nickyux, Devs.Kyuuhachi],
    settings,

    gateway: {
        messageCreate: {
            after: (message: PhoenixMessage) => { remember(message); }
        },
        messageUpdate: {
            before(message: PhoenixMessage) {
                const logged = messages.get(message.id);
                if (!logged || typeof message.content !== "string" || logged.content === message.content) return;

                if (settings.store.logEdits && !shouldIgnore(logged, message.channel_id, message.guild_id))
                    logged.edits.push(logged.content);
                logged.content = message.content;
            },
            after: (message: PhoenixMessage) => { accessory?.update?.(message.id); }
        },
        messageDelete: {
            before(event: DeleteEvent & { id: string; }) {
                if (keepDeleted(event.id, event)) return false;
            }
        },
        messageDeleteBulk: {
            before(event: DeleteEvent & { ids: string[]; }) {
                const ids = event.ids.filter(id => !keepDeleted(id, event));
                return ids.length ? { ...event, ids } : false;
            }
        }
    },

    setup() {
        accessory = phoenix.ui.addMessageAccessory({
            render({ messageId, message }) {
                // Messages from the channel history never arrive as gateway events, so remember them once they are shown
                const logged = message ? remember(message) : messages.get(messageId);
                if (!logged || !logged.deleted && !logged.edits.length) return;

                const lines = logged.edits.map(content => `${content} (edited)`);
                if (logged.deleted) lines.push("(deleted)");

                return {
                    text: lines.join("\n"),
                    color: logged.deleted ? RED : GREY,
                    ...(logged.deleted && { tint: RED })
                };
            }
        });

        return [
            accessory,
            phoenix.ui.addMessageAction({
                label: "Remove Deleted Message",
                danger: true,
                visible: ({ messageId }) => !!messages.get(messageId)?.deleted,
                onPress({ messageId, channelId }) {
                    messages.delete(messageId);
                    phoenix.enqueue(phoenix.gateway.messageDelete!, { id: messageId, channel_id: channelId });
                }
            })
        ];
    },

    stop() {
        accessory = undefined;
        messages.clear();
    }
});
