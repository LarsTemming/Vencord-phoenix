/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { editJson } from "../json";
import { definePhoenixPlugin, LoadedMessages, PhoenixMessage } from "../runtime";

const MAX_MESSAGES = 5000;

const settings = definePluginSettings({
    userList: {
        description: "List of user ids to allow or exempt pings for (separated by commas or spaces)",
        type: OptionType.STRING,
        default: "",
        multiline: true
    },
    roleList: {
        description: "List of role ids to allow or exempt pings for (separated by commas or spaces)",
        type: OptionType.STRING,
        default: "",
        multiline: true
    },
    shouldPingListed: {
        description: "Behaviour",
        type: OptionType.SELECT,
        options: [
            {
                label: "Do not ping the listed users / roles",
                value: false,
            },
            {
                label: "Only ping the listed users / roles",
                value: true,
                default: true,
            },
        ],
    }
});

/** `editJson` marks ids that are numbers */
const getDigits = (id: unknown) => String(id).replace(/\D/g, "");

/** The author of a message and their roles. A reply only has the id of the message it is for */
const authors = new Map<string, string[]>();

function remember({ id, author, member }: PhoenixMessage) {
    // Downloaded messages don't have the roles
    if (!member && authors.has(id)) return;
    authors.set(id, [author.id, ...member?.roles ?? []]);
    if (authors.size > MAX_MESSAGES) authors.delete(authors.keys().next().value!);
}

function mayPing(messageId: unknown) {
    const { userList, roleList, shouldPingListed } = settings.store;
    const listed = `${userList},${roleList}`.split(/[\s,]+/);
    const isListed = !!authors.get(getDigits(messageId))?.some(id => listed.includes(id));
    return shouldPingListed === isListed;
}

export default definePhoenixPlugin({
    name: "NoReplyMention",
    description: "Disables reply pings",
    authors: [Devs.DustyAngel47, Devs.rae, Devs.pylix, Devs.outfoxxed],
    settings,

    ...phoenix.gateway.messageCreate && {
        gateway: {
            messageCreate: { after: remember },
            messagesLoaded: { after: ({ messages }: LoadedMessages) => { messages.forEach(remember); } }
        }
    },

    setup: () => [
        phoenix.discord.onRequest({ method: "POST", pathSuffix: "/messages" }, req => {
            if (!req.body.includes('"message_reference"')) return;

            return {
                body: editJson(req.body, message => {
                    const reference = message.message_reference;
                    // Forwards also have a message reference, with type 1
                    if (!reference || reference.type === 1 || mayPing(reference.message_id)) return;

                    message.allowed_mentions = {
                        parse: ["users", "roles", "everyone"],
                        ...message.allowed_mentions,
                        replied_user: false
                    };
                })
            };
        })
    ],

    stop: () => authors.clear()
});
