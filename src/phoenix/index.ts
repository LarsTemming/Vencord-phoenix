/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import "./polyfills";

import clearURLs from "@plugins/clearURLs";
import friendInvites from "@plugins/friendInvites";
import unindent from "@plugins/unindent";

import { initPlugins } from "./pluginManager";
import { copyUserURLs, disableCallIdle, noPendingCount, plainFolderIcon, viewIcons } from "./plugins/clientTweaks";
import customCommands from "./plugins/customCommands";
import messageLogger from "./plugins/messageLogger";
import noReplyMention from "./plugins/noReplyMention";
import noTrack from "./plugins/noTrack";
import sendTimestamps from "./plugins/sendTimestamps";
import silentMessageToggle from "./plugins/silentMessageToggle";
import silentTyping from "./plugins/silentTyping";
import textReplace from "./plugins/textReplace";
import unsuppressEmbeds from "./plugins/unsuppressEmbeds";
import viewRaw from "./plugins/viewRaw";

initPlugins([
    // Shared with the regular Vencord build
    clearURLs,
    friendInvites,
    unindent,

    copyUserURLs,
    customCommands,
    disableCallIdle,
    messageLogger,
    noPendingCount,
    noReplyMention,
    noTrack,
    plainFolderIcon,
    sendTimestamps,
    silentMessageToggle,
    silentTyping,
    textReplace,
    unsuppressEmbeds,
    viewIcons,
    viewRaw
].sort((a, b) => a.name.localeCompare(b.name)));
