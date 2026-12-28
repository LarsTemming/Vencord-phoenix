/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { editJson } from "../json";
import { definePhoenixPlugin } from "../runtime";

const settings = definePluginSettings({
    disableAnalytics: {
        type: OptionType.BOOLEAN,
        description: "Block Discord's tracking analytics and metrics",
        default: true
    },
    allowBadgeTracking: {
        type: OptionType.BOOLEAN,
        description: "Still send the events needed for badges to track your progress (eg: hours played, hours streamed)",
        default: true
    }
});

interface AnalyticsEvent {
    type: string;
    properties?: Record<string, unknown>;
}

const GameEvents = new Set(["launch_game", "running_game_heartbeat"]);
const StreamEvents = new Set(["media_session_joined", "video_stream_started", "video_stream_ended"]);

const isBadgeEvent = ({ type, properties }: AnalyticsEvent) =>
    GameEvents.has(type)
    || StreamEvents.has(type) && properties?.context === "stream" && properties.participant_type !== "receiver";

const Blocked = { response: { status: 204 } };

function filterAnalytics(body: string) {
    if (!settings.store.allowBadgeTracking) return Blocked;

    let remaining = 0;
    try {
        const filtered = editJson(body, value => {
            value.events = value.events.filter(isBadgeEvent);
            remaining = value.events.length;
        });
        return remaining ? { body: filtered } : Blocked;
    } catch {
        return Blocked;
    }
}

export default definePhoenixPlugin({
    name: "NoTrack",
    description: "Disable Discord's tracking (analytics/'science') and metrics",
    authors: [Devs.Cyn, Devs.Ven, Devs.Nuckyz, Devs.Arrow, Devs.Cramber],
    required: true,
    settings,

    setup: () => [
        phoenix.discord.onRequest({ pathPrefix: "/science" }, req => {
            if (settings.store.disableAnalytics) return filterAnalytics(req.body);
        }),
        phoenix.discord.onRequest({ pathPrefix: "/metrics" }, () => {
            if (settings.store.disableAnalytics) return Blocked;
        })
    ]
});
