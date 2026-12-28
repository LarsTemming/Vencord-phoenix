/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { discordRequest } from "./discord";

// Phoenix has no webpack modules. These are replacements for the ones that shared plugins look up
const modules: Record<string, any>[] = [
    {
        createFriendInvite: () => discordRequest("POST", "/users/@me/invites", {}),
        getAllFriendInvites: () => discordRequest("GET", "/users/@me/invites"),
        revokeFriendInvites: () => discordRequest("DELETE", "/users/@me/invites")
    }
];

export function findByPropsLazy(...props: string[]) {
    const module = modules.find(m => props.every(prop => prop in m));
    if (!module) throw new Error(`No Phoenix replacement for the webpack module with props ${props.join(", ")}`);

    return module;
}
