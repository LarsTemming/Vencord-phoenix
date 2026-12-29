/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { getCurrentUserId } from "../compat/discord";
import { definePhoenixPlugin, PhoenixEmbed, PhoenixMessage } from "../runtime";
import { addsEmbeds } from "./addedEmbeds";

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

// Old Discord Android clients have a delay of around 17 days
const DISCORD_KT_DELAY = 1471228928;

const RED = 0xF23F43;
const YELLOW = 0xF0B232;
const GREEN = 0x23A55A;
const GREY = 0x949BA4;

const settings = definePluginSettings({
    latency: {
        type: OptionType.NUMBER,
        description: "Threshold in seconds for latency indicator",
        default: 2,
        min: 0
    },
    detectDiscordKotlin: {
        type: OptionType.BOOLEAN,
        description: "Detect old Discord Android clients",
        default: true
    },
    showMillis: {
        type: OptionType.BOOLEAN,
        description: "Show milliseconds",
        default: false
    },
    ignoreSelf: {
        type: OptionType.BOOLEAN,
        description: "Don't add indicator to your own messages",
        default: false
    }
});

/** In milliseconds, but not since 1970 */
const getTime = (snowflake: string) => Number(BigInt(snowflake) >> 22n);

function formatDuration(duration: number) {
    const parts = Object.entries({
        day: Math.floor(duration / DAY),
        hour: Math.floor(duration / HOUR) % 24,
        minute: Math.floor(duration / MINUTE) % 60,
        second: Math.floor(duration / SECOND) % 60,
        millisecond: duration % SECOND
    }).filter(([, count]) => count > 0).map(([unit, count]) => `${count} ${unit}${count === 1 ? "" : "s"}`);

    const last = parts.pop() ?? "0 seconds";
    return parts.length ? `${parts.join(" ")} and ${last}` : last;
}

function getLatency({ id, nonce, author }: PhoenixMessage): PhoenixEmbed[] {
    const { latency, detectDiscordKotlin, showMillis, ignoreSelf } = settings.store;
    // The nonce of bots and some other clients is not the time
    if (!nonce || !/^\d{17,20}$/.test(String(nonce)) || author.bot) return [];
    if (ignoreSelf && author.id === getCurrentUserId()) return [];

    let delta = getTime(id) - getTime(String(nonce));
    if (!showMillis) delta = Math.round(delta / SECOND) * SECOND;

    let isDiscordKotlin = false;
    if (-delta >= DISCORD_KT_DELAY - DAY) {
        isDiscordKotlin = detectDiscordKotlin;
        delta += DISCORD_KT_DELAY;
    }

    const duration = Math.abs(delta);
    if (duration > DAY) return [];

    const isAhead = delta < 0;
    const isLate = duration >= latency * SECOND;
    if (!isLate && !isDiscordKotlin) return [];

    const lines: string[] = [];
    if (isLate) {
        lines.push(isAhead
            ? `This user's clock is ${formatDuration(duration)} ahead`
            : `This message was sent with a delay of ${formatDuration(duration)}`);
    }
    if (isDiscordKotlin) lines.push("This user is probably on an old Discord app for Android");

    const color = isDiscordKotlin ? GREEN
        : isAhead || delta >= 2 * MINUTE ? GREY
            : delta >= latency * SECOND * 2 ? RED : YELLOW;
    return [{ type: "rich", color, footer: { text: lines.join(". ") } }];
}

// Only new messages have the time they were sent
const { before, clear } = addsEmbeds((message, previous) => message.nonce ? getLatency(message) : previous);

export default definePhoenixPlugin({
    name: "MessageLatency",
    description: "Displays an indicator for messages that took ≥n seconds to send",
    authors: [Devs.arHSM],
    settings,
    gateway: { messageCreate: { before }, messageUpdate: { before } },
    stop: clear
});
