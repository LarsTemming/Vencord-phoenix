/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

/** Sends a request to Discord's API as the current user and throws if it fails */
export async function discordRequest<T = any>(method: string, path: string, body?: object): Promise<T> {
    const res = await phoenix.discord.request(path, { method, body });
    if (!res.ok) throw new Error(`${method} ${path} failed with HTTP ${res.status}`);

    return res.status === 204 ? undefined as T : res.json<T>();
}

export function sendMessage(channelId: string, data: { content: string; }) {
    return discordRequest("POST", `/channels/${channelId}/messages`, { content: data.content, tts: false });
}

export function getCurrentUserId() {
    return phoenix.here?.().userId ?? null;
}
