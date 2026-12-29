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
import { changesEach } from "./history";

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
    /** The last version Discord sent, to show the message again after it is deleted */
    payload: PhoenixMessage;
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
        deleted: false,
        payload: message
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
    // Downloaded messages don't have it
    if (guild_id) message.payload = { ...message.payload, guild_id };
    accessory?.update?.(id);
    return true;
}

/**
 * Without access to the interface, the log is added to the message itself, as small text.
 * Phoenix then gets an edit instead of the original event
 */
function withLog({ payload, content, edits, deleted, authorId }: LoggedMessage): PhoenixMessage {
    const small = (text: string) => text.split("\n").map(line => `-# ${line}`);
    // Your own messages would have the log in the text box when you edit them
    const shownEdits = authorId === getCurrentUserId() ? [] : edits;

    const lines = shownEdits.flatMap(edit => small(`${edit} (edited)`));
    if (content) lines.push(content);
    if (deleted) lines.push(...small("(deleted)"));

    return { ...payload, nonce: undefined, content: lines.join("\n") };
}

/** Returns what to show instead of a new version of a message, if that has edits */
function logEdit(message: PhoenixMessage) {
    const logged = messages.get(message.id);
    if (!logged) return;

    logged.payload = { ...logged.payload, ...message };
    if (typeof message.content !== "string") return;

    if (logged.content !== message.content) {
        if (settings.store.logEdits && !shouldIgnore(logged, message.channel_id, logged.payload.guild_id))
            logged.edits.push(logged.content);
        logged.content = message.content;
    }
    if (!phoenix.ui && logged.edits.length) return withLog(logged);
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
            before: logEdit,
            after: (message: PhoenixMessage) => { accessory?.update?.(message.id); }
        },
        messagesLoaded: {
            // Those that changed since Phoenix last had them count as edited too
            before: changesEach(message => {
                remember(message);
                return logEdit(message);
            })
        },
        messageDelete: {
            before(event: DeleteEvent & { id: string; }) {
                if (!keepDeleted(event.id, event)) return;
                if (phoenix.ui) return false;

                return phoenix.replaceEvent!(phoenix.gateway.messageUpdate!, withLog(messages.get(event.id)!));
            }
        },
        messageDeleteBulk: {
            before(event: DeleteEvent & { ids: string[]; }) {
                // One event can only become one edit
                if (!phoenix.ui) return;

                const ids = event.ids.filter(id => !keepDeleted(id, event));
                return ids.length ? { ...event, ids } : false;
            }
        }
    },

    setup() {
        // Also has the edits that aren't shown, like those of your own messages
        const copyEdits = phoenix.messageButtons?.addCopy({
            label: "Copy Edit History",
            icon: "PaperClock",
            text(messageId) {
                const logged = messages.get(messageId);
                return logged?.edits.length ? [...logged.edits, logged.content].join("\n\n") : undefined;
            }
        });
        if (!phoenix.ui) return [copyEdits];

        accessory = phoenix.ui.addMessageAccessory({
            render({ messageId, message }) {
                // Without `messagesLoaded`, messages from the channel history are only known once they are shown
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
            copyEdits,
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
