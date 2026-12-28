/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { Devs } from "@utils/constants";

import { definePhoenixPlugin } from "../runtime";

function toTimestamp(match: string, hourText: string, minuteText: string, period?: string) {
    let hour = Number(hourText);
    const minute = Number(minuteText);
    if (hour > 24 || minute > 59 || period && hour > 12) return match;

    if (period) hour = hour % 12 + (period.toUpperCase() === "PM" ? 12 : 0);

    const date = new Date();
    date.setHours(hour, minute, 0, 0);
    if (date.getTime() < Date.now()) date.setDate(date.getDate() + 1);

    return `<t:${Math.round(date.getTime() / 1000)}:t>`;
}

export default definePhoenixPlugin({
    name: "SendTimestamps",
    description: "Turns times in backticks into timestamps when you send them, for example `17:59` or `12:00 AM`",
    authors: [Devs.Ven, Devs.Tyler, Devs.Grzesiek11],

    onBeforeMessageSend(_, message) {
        message.content = message.content.replace(/`(\d{1,2}):(\d{2}) ?(AM|PM)?`/gi, toTimestamp);
    }
});
