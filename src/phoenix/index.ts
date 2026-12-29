/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import "./polyfills";

import clearURLs from "@plugins/clearURLs";
import friendInvites from "@plugins/friendInvites";

import { initPlugins } from "./pluginManager";
import anonymiseFileNames from "./plugins/anonymiseFileNames";
import { disableCallIdle, noPendingCount, plainFolderIcon, showAllMessageButtons } from "./plugins/clientTweaks";
import customCommands from "./plugins/customCommands";
import customRPC from "./plugins/customRPC";
import { copyEmojiMarkdown, copyFileContents, copyUserURLs, reverseImageSearch, viewIcons, viewRaw, voiceDownload } from "./plugins/messageButtons";
import messageLatency from "./plugins/messageLatency";
import messageLinkEmbeds from "./plugins/messageLinkEmbeds";
import messageLogger from "./plugins/messageLogger";
import musicRichPresence from "./plugins/musicRichPresence";
import noReplyMention from "./plugins/noReplyMention";
import noTrack from "./plugins/noTrack";
import onePingPerDM from "./plugins/onePingPerDM";
import sendTimestamps from "./plugins/sendTimestamps";
import silentMessageToggle from "./plugins/silentMessageToggle";
import silentTyping from "./plugins/silentTyping";
import textReplace from "./plugins/textReplace";
import translate from "./plugins/translate";
import unindent from "./plugins/unindent";
import unsuppressEmbeds from "./plugins/unsuppressEmbeds";

// These only need to see the requests that Phoenix sends
const requestPlugins = [anonymiseFileNames, clearURLs, customCommands, noReplyMention, noTrack, sendTimestamps, silentMessageToggle, silentTyping, textReplace, unindent];

// These change the events that Phoenix gets, which also works without access to the interface
const eventPlugins = [messageLatency, messageLinkEmbeds, messageLogger, onePingPerDM];

const buttonPlugins = [copyEmojiMarkdown, copyFileContents, copyUserURLs, reverseImageSearch, viewIcons, viewRaw, voiceDownload];

const activityPlugins = [customRPC, musicRichPresence];

const commandPlugins = [friendInvites];

const interfacePlugins = [unsuppressEmbeds];

initPlugins([
    ...requestPlugins,
    ...activityPlugins,
    ...phoenix.gateway.messageDelete ? eventPlugins : [],
    ...phoenix.messageButtons ? buttonPlugins : [],
    ...phoenix.showAllMessageButtons ? [showAllMessageButtons] : [],
    ...phoenix.disableCallIdle ? [disableCallIdle] : [],
    ...phoenix.hideCount ? [noPendingCount] : [],
    ...phoenix.plainFolderIcons ? [plainFolderIcon] : [],
    ...phoenix.translateMessages ? [translate] : [],
    ...phoenix.commands ? commandPlugins : [],
    ...phoenix.ui ? interfacePlugins : []
].sort((a, b) => a.name.localeCompare(b.name)));
