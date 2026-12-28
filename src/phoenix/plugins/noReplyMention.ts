/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { Devs } from "@utils/constants";

import { editJson } from "../json";
import { definePhoenixPlugin } from "../runtime";

export default definePhoenixPlugin({
    name: "NoReplyMention",
    description: "Disables reply pings",
    authors: [Devs.DustyAngel47, Devs.rae, Devs.pylix, Devs.outfoxxed],

    setup: () => [
        phoenix.discord.onRequest({ method: "POST", pathSuffix: "/messages" }, req => {
            if (!req.body.includes('"message_reference"')) return;

            return {
                body: editJson(req.body, message => {
                    // Forwards also have a message reference, with type 1
                    if (!message.message_reference || message.message_reference.type === 1) return;

                    message.allowed_mentions = {
                        parse: ["users", "roles", "everyone"],
                        ...message.allowed_mentions,
                        replied_user: false
                    };
                })
            };
        })
    ]
});
