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
import { disableCallIdle, noPendingCount, plainFolderIcon } from "./plugins/clientTweaks";
import customCommands from "./plugins/customCommands";
import messageLogger from "./plugins/messageLogger";
import { copyEmojiMarkdown, copyUserURLs, viewIcons, viewRaw, voiceDownload } from "./plugins/messageMenu";
import noReplyMention from "./plugins/noReplyMention";
import noTrack from "./plugins/noTrack";
import sendTimestamps from "./plugins/sendTimestamps";
import silentMessageToggle from "./plugins/silentMessageToggle";
import silentTyping from "./plugins/silentTyping";
import textReplace from "./plugins/textReplace";
import translate from "./plugins/translate";
import unindent from "./plugins/unindent";
import unsuppressEmbeds from "./plugins/unsuppressEmbeds";

// These only need to see the requests that Phoenix sends
const requestPlugins = [anonymiseFileNames, clearURLs, customCommands, noReplyMention, noTrack, sendTimestamps, silentMessageToggle, silentTyping, textReplace, unindent];

// Also shows deleted messages without access to the interface, by changing the events Phoenix gets
const eventPlugins = [messageLogger];

const menuPlugins = [copyEmojiMarkdown, copyUserURLs, viewIcons, viewRaw, voiceDownload];

const commandPlugins = [friendInvites];

const interfacePlugins = [unsuppressEmbeds];

initPlugins([
    ...requestPlugins,
    ...phoenix.gateway.messageDelete ? eventPlugins : [],
    ...phoenix.menus ? menuPlugins : [],
    ...phoenix.disableCallIdle ? [disableCallIdle] : [],
    ...phoenix.hideCount ? [noPendingCount] : [],
    ...phoenix.plainFolderIcons ? [plainFolderIcon] : [],
    ...phoenix.translateMessages ? [translate] : [],
    ...phoenix.commands ? commandPlugins : [],
    ...phoenix.ui ? interfacePlugins : []
].sort((a, b) => a.name.localeCompare(b.name)));
