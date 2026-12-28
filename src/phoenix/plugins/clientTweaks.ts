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
        noPendingCountSettings.store.hideFriendRequestsCount ? phoenix.ui.hideCount?.("friendRequests") : undefined,
        noPendingCountSettings.store.hideMessageRequestsCount ? phoenix.ui.hideCount?.("messageRequests") : undefined
    ]
});

export const disableCallIdle = definePhoenixPlugin({
    name: "DisableCallIdle",
    description: "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.",
    authors: [Devs.Nuckyz],
    setup: () => [phoenix.ui.disableCallIdle?.("dmCall"), phoenix.ui.disableCallIdle?.("guildAfk")]
});

export const plainFolderIcon = definePhoenixPlugin({
    name: "PlainFolderIcon",
    description: "Dont show the small guild icons in folders",
    authors: [Devs.botato],
    setup: () => [phoenix.ui.plainFolderIcons?.()]
});

export const viewIcons = definePhoenixPlugin({
    name: "ViewIcons",
    description: "Lets you copy and save avatars that are opened in the media viewer",
    authors: [Devs.Ven, Devs.TheKodeToad, Devs.Nuckyz, Devs.nyx],
    setup: () => [phoenix.ui.unlockAvatarViewer?.()]
});

export const copyUserURLs = definePhoenixPlugin({
    name: "CopyUserURLs",
    description: "Adds a 'Copy User URL' option to the user context menu.",
    authors: [Devs.castdrian],
    setup: () => [
        phoenix.ui.addMenuAction?.({
            target: "user",
            label: "Copy User URL",
            onPress: ({ id }) => phoenix.ui.copy(`<https://discord.com/users/${id}>`)
        })
    ]
});
