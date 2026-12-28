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

// These only need to see the requests that Phoenix sends
const requestPlugins = [clearURLs, noReplyMention, noTrack, sendTimestamps, silentTyping, textReplace, unindent];

// Also shows deleted messages without access to the interface, by changing the events Phoenix gets
const eventPlugins = [messageLogger];

const commandPlugins = [customCommands, friendInvites];

const interfacePlugins = [
    copyUserURLs,
    disableCallIdle,
    noPendingCount,
    plainFolderIcon,
    silentMessageToggle,
    unsuppressEmbeds,
    viewIcons,
    viewRaw
];

initPlugins([
    ...requestPlugins,
    ...phoenix.gateway.messageDelete ? eventPlugins : [],
    ...phoenix.commands ? commandPlugins : [],
    ...phoenix.ui ? interfacePlugins : []
].sort((a, b) => a.name.localeCompare(b.name)));
