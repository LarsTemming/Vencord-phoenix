/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { PhoenixMessage } from "../runtime";

export function getAvatarUrl({ id, avatar }: PhoenixMessage["author"], size: number) {
    if (!avatar) return;
    const format = avatar.startsWith("a_") ? "gif" : "png";
    return `https://cdn.discordapp.com/avatars/${id}/${avatar}.${format}?size=${size}`;
}

/** The first image that was sent in a message, or that a link in it leads to */
export function getImage({ attachments, embeds }: PhoenixMessage) {
    const image = attachments?.find(attachment => attachment.content_type?.startsWith("image/"));
    if (image) {
        const { url, proxy_url, width, height } = image;
        return { url, proxy_url, width, height };
    }
    const embed = embeds?.find(({ type }) => type === "image");
    return embed?.image ?? embed?.thumbnail;
}
