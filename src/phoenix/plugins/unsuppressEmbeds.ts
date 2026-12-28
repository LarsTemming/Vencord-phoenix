/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { Devs } from "@utils/constants";
import { Logger } from "@utils/Logger";

import { discordRequest } from "../compat/discord";
import { definePhoenixPlugin, MessageContext } from "../runtime";

const EMBED_SUPPRESSED = 1 << 2;

const isSuppressed = ({ message }: MessageContext) => ((message?.flags ?? 0) & EMBED_SUPPRESSED) !== 0;

function toggleEmbeds({ messageId, channelId, message }: MessageContext) {
    discordRequest("PATCH", `/channels/${channelId}/messages/${messageId}`, { flags: (message?.flags ?? 0) ^ EMBED_SUPPRESSED })
        .catch(e => {
            new Logger("UnsuppressEmbeds").error(e);
            phoenix.ui.toast("Failed to change the embeds of this message");
        });
}

export default definePhoenixPlugin({
    name: "UnsuppressEmbeds",
    description: "Allows you to unsuppress embeds in messages",
    authors: [Devs.rad, Devs.HypedDomi],

    setup: () => [
        phoenix.ui.addMessageAction({
            label: "Unsuppress Embeds",
            visible: isSuppressed,
            onPress: toggleEmbeds
        }),
        phoenix.ui.addMessageAction({
            label: "Suppress Embeds",
            danger: true,
            visible: ctx => !isSuppressed(ctx) && !!ctx.message?.embeds?.length,
            onPress: toggleEmbeds
        })
    ]
});
