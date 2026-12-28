/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

const TokenRegex = /"(?:[^"\\]|\\.)*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g;
const MARKER = "vc-bigint:";

/** Edits a JSON string without corrupting integers above 2^53, such as numeric snowflakes and nonces */
export function editJson(json: string, edit: (value: any) => void): string {
    const value = JSON.parse(json.replace(TokenRegex, token =>
        /^-?\d{16,}$/.test(token) ? `"${MARKER}${token}"` : token
    ));

    edit(value);

    return JSON.stringify(value).replace(new RegExp(`"${MARKER}(-?\\d+)"`, "g"), "$1");
}
