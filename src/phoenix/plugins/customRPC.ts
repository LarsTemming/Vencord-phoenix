/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { Logger } from "@utils/Logger";
import { OptionType } from "@utils/types";
import { ActivityType } from "@vencord/discord-types/enums";

import { definePhoenixPlugin, LocalActivity } from "../runtime";
import { clip, toLine, toLink } from "./activityText";

const logger = new Logger("CustomRPC");

const enum TimestampMode {
    NONE,
    NOW,
    TIME
}

const text = (description: string, displayName?: string) =>
    ({ type: OptionType.STRING, description, displayName, default: "", onChange: () => update() }) as const;
const number = (description: string) =>
    ({ type: OptionType.NUMBER, description, default: 0, min: 0, max: 10000, onChange: () => update() }) as const;

const settings = definePluginSettings({
    appID: text("Application ID, from the Discord Developer Portal. This is required", "Application ID"),
    appName: text("Name to show. Leave this empty for the name of the application", "Application Name"),
    type: {
        type: OptionType.SELECT,
        description: "Activity type",
        onChange: () => update(),
        options: [
            { label: "Playing", value: ActivityType.PLAYING, default: true },
            { label: "Listening", value: ActivityType.LISTENING },
            { label: "Watching", value: ActivityType.WATCHING },
            { label: "Competing", value: ActivityType.COMPETING }
        ]
    },
    details: text("First line"),
    detailsURL: text("Link of the first line", "Details URL"),
    state: text("Second line"),
    stateURL: text("Link of the second line", "State URL"),
    timestampMode: {
        type: OptionType.SELECT,
        description: "Timestamp mode",
        onChange: () => update(),
        options: [
            { label: "None", value: TimestampMode.NONE, default: true },
            { label: "Since Discord opened or you turned this on", value: TimestampMode.NOW },
            { label: "Same as your current time", value: TimestampMode.TIME }
        ]
    },
    imageBig: text("Link of the large image, or its name in the application", "Big Image"),
    imageBigTooltip: text("Text for the large image", "Big Image Tooltip"),
    imageSmall: text("Link of the small image, or its name in the application", "Small Image"),
    imageSmallTooltip: text("Text for the small image", "Small Image Tooltip"),
    buttonOneText: text("Text of the first button"),
    buttonOneURL: text("Link of the first button", "Button One URL"),
    buttonTwoText: text("Text of the second button"),
    buttonTwoURL: text("Link of the second button", "Button Two URL"),
    partySize: number("People in your party. 0 shows no party"),
    partyMaxSize: number("Most people that fit in your party. 0 shows no party")
});

let startedAt = 0;
let revision = 0;

function getTimestamps() {
    const now = new Date();
    switch (settings.store.timestampMode) {
        case TimestampMode.NOW:
            return { start: startedAt };
        case TimestampMode.TIME:
            return { start: Math.floor(now.setHours(0, 0, 0, 0) / 1000) };
    }
}

function getImage(name: string) {
    return /^https?:/.test(name.trim()) ? toLink(name, 300) : name.trim() || undefined;
}

function createActivity(): LocalActivity | undefined {
    const {
        appID, appName, type, details, detailsURL, state, stateURL, imageBig, imageBigTooltip, imageSmall, imageSmallTooltip,
        buttonOneText, buttonOneURL, buttonTwoText, buttonTwoURL, partySize, partyMaxSize
    } = settings.store;

    const application_id = appID.trim();
    if (!/^\d{16,21}$/.test(application_id)) {
        logger.warn(application_id ? "The application ID is wrong" : "This needs an application ID, see the settings window");
        return;
    }

    const large_image = getImage(imageBig);
    const small_image = getImage(imageSmall);
    const buttons = [[buttonOneText, buttonOneURL], [buttonTwoText, buttonTwoURL]].flatMap(([label, link]) => {
        const url = toLink(link);
        return label.trim() && url ? [{ label: clip(label.trim(), 32), url }] : [];
    });

    return {
        application_id,
        type,
        name: toLine(appName),
        details: toLine(details),
        details_url: toLink(detailsURL),
        state: toLine(state),
        state_url: toLink(stateURL),
        timestamps: getTimestamps(),
        assets: large_image || small_image ? {
            large_image,
            large_text: large_image && toLine(imageBigTooltip),
            small_image,
            small_text: small_image && toLine(imageSmallTooltip)
        } : undefined,
        buttons: buttons.length ? buttons : undefined,
        party: partySize && partyMaxSize ? { size: [Math.min(partySize, partyMaxSize), partyMaxSize] } : undefined
    };
}

/** Waits a moment, because several settings can change right after each other */
async function update() {
    const current = ++revision;
    await phoenix.sleep(1000);
    if (current === revision && startedAt) phoenix.setActivity("CustomRPC", createActivity());
}

export default definePhoenixPlugin({
    name: "CustomRPC",
    description: "Add a fully customisable Rich Presence (Game status) to your Discord profile",
    authors: [Devs.captain, Devs.AutumnVN, Devs.nin0dev, Devs.c0nnorgg],
    settings,
    start() {
        startedAt = Math.floor(Date.now() / 1000);
        return update();
    },
    stop() {
        startedAt = 0;
        phoenix.setActivity("CustomRPC");
    }
});
