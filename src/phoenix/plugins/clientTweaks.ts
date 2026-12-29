/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { definePhoenixPlugin } from "../runtime";

// Plugins whose whole feature is a single call into the runtime

const noPendingCountSettings = definePluginSettings({
    hideFriendRequestsCount: {
        type: OptionType.BOOLEAN,
        description: "Hide incoming friend requests count",
        default: true,
        restartNeeded: true
    },
    hideMessageRequestsCount: {
        type: OptionType.BOOLEAN,
        description: "Hide message requests count",
        default: true,
        restartNeeded: true
    }
});

export const noPendingCount = definePhoenixPlugin({
    name: "NoPendingCount",
    description: "Removes the ping count of incoming friend requests and message requests.",
    authors: [Devs.amia],
    settings: noPendingCountSettings,
    setup: () => [
        noPendingCountSettings.store.hideFriendRequestsCount ? phoenix.hideCount!("friendRequests") : undefined,
        noPendingCountSettings.store.hideMessageRequestsCount ? phoenix.hideCount!("messageRequests") : undefined
    ]
});

export const disableCallIdle = definePhoenixPlugin({
    name: "DisableCallIdle",
    description: "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.",
    authors: [Devs.Nuckyz],
    setup: () => [phoenix.disableCallIdle!("dmCall"), phoenix.disableCallIdle!("guildAfk")]
});

export const showAllMessageButtons = definePhoenixPlugin({
    name: "ShowAllMessageButtons",
    description: "Always show all message buttons, except for Delete, no matter if you are holding the shift key or not.",
    authors: [Devs.Nuckyz],
    setup: () => [phoenix.showAllMessageButtons!()]
});

export const plainFolderIcon = definePhoenixPlugin({
    name: "PlainFolderIcon",
    description: "Dont show the small guild icons in folders",
    authors: [Devs.botato],
    setup: () => [phoenix.plainFolderIcons!()]
});
