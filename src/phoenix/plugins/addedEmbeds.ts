/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { PhoenixEmbed, PhoenixMessage } from "../runtime";

const MAX_MESSAGES = 2000;

/**
 * Shows something below messages by adding embeds to them. Unlike text, those don't end up in the text box when you
 * edit your message, and other plugins don't mistake them for an edit.
 * `getEmbeds` also gets what it returned for the message before, because updates don't have everything
 */
export function addsEmbeds(getEmbeds: (message: PhoenixMessage, previous: PhoenixEmbed[]) => PhoenixEmbed[]) {
    const added = new Map<string, PhoenixEmbed[]>();

    return {
        before(message: PhoenixMessage) {
            // Phoenix keeps the ones it has if an update has none
            if (!Array.isArray(message.embeds)) return;

            const embeds = getEmbeds(message, added.get(message.id) ?? []);
            if (!embeds.length) {
                added.delete(message.id);
                return;
            }
            added.set(message.id, embeds);
            if (added.size > MAX_MESSAGES) added.delete(added.keys().next().value!);

            return { ...message, embeds: [...message.embeds, ...embeds] };
        },
        clear: () => added.clear()
    };
}
