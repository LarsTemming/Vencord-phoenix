/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// Phoenix refuses the whole activity if a part of it is too long or too short

export function clip(text: string, maxLength: number) {
    const characters = [...text];
    return characters.length > maxLength ? `${characters.slice(0, maxLength - 1).join("")}…` : text;
}

/** Leaves out empty text, and makes a single character long enough */
export function toLine(text: string | undefined) {
    const line = text?.trim();
    if (!line) return;
    return [...line].length === 1 ? `${line}\u200B` : clip(line, 128);
}

export function toLink(url: string | undefined, maxLength = 256) {
    const link = url?.trim();
    return link && /^https?:\/\/[\x21-\x7E]+$/.test(link) && link.length <= maxLength ? link : undefined;
}
