/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { CopyText, definePhoenixPlugin, PhoenixMessage } from "../runtime";
import { getKnownMessage, remembersMessages } from "./knownMessages";
import { getAvatarUrl, getImage } from "./messageMedia";

// Plugins that add something to copy for a message, with a button that shows up when you hover over it

const IS_VOICE_MESSAGE = 1 << 13;

const addCopy = (label: string, icon: string, getText: (message: PhoenixMessage) => CopyText | undefined) =>
    phoenix.messageButtons!.addCopy({
        label,
        icon,
        text(messageId) {
            const message = getKnownMessage(messageId);
            return message && getText(message);
        }
    });

export const viewRaw = definePhoenixPlugin({
    name: "ViewRaw",
    description: "Copy the raw content/data of messages that arrived while Discord was open, with buttons that show up when you hover over them",
    authors: [Devs.KingFish, Devs.Ven, Devs.rad, Devs.ImLvna],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Raw Content", "Text", message => message.content || undefined),
        addCopy("Copy Message JSON", "AngleBrackets", message => JSON.stringify(message, null, 4))
    ]
});

export const copyUserURLs = definePhoenixPlugin({
    name: "CopyUserURLs",
    description: "Adds a 'Copy User URL' button to messages that arrived while Discord was open",
    authors: [Devs.castdrian],
    ...remembersMessages,
    // Webhooks have no profile
    setup: () => [addCopy("Copy User URL", "IdCard", ({ author, webhook_id }) => webhook_id ? undefined : `<https://discord.com/users/${author.id}>`)]
});

export const viewIcons = definePhoenixPlugin({
    name: "ViewIcons",
    description: "Adds a 'Copy Avatar URL' button to messages that arrived while Discord was open",
    authors: [Devs.Ven, Devs.TheKodeToad, Devs.Nuckyz, Devs.nyx],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Avatar URL", "UserCircle", ({ author }) => getAvatarUrl(author, 4096))
    ]
});

export const copyEmojiMarkdown = definePhoenixPlugin({
    name: "CopyEmojiMarkdown",
    description: "Adds a 'Copy Emoji Markdown' button to messages with custom emojis that arrived while Discord was open",
    authors: [Devs.HappyEnderman, Devs.Vishnya],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Emoji Markdown", "ChatSmile", ({ content }) => {
            const emojis = content.match(/<a?:\w+:\d+>/g);
            return emojis ? [...new Set(emojis)].join(" ") : undefined;
        })
    ]
});

export const voiceDownload = definePhoenixPlugin({
    name: "VoiceDownload",
    description: "Adds a 'Copy Voice Message URL' button to voice messages that arrived while Discord was open. Open it in a browser to download the message",
    authors: [Devs.puv],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Voice Message URL", "Download", ({ flags, attachments }) =>
            (flags ?? 0) & IS_VOICE_MESSAGE ? attachments?.[0]?.url : undefined
        )
    ]
});

const MAX_FILE_SIZE = 1024 * 1024;
const textTypeRegex = /^text\/|^application\/(?:[\w.-]+\+)?(?:json|xml|javascript|x-javascript|yaml|x-yaml|toml|sql|x-sh)\b/;
const textFileRegex = /\.(?:txt|log|md|csv|json|ya?ml|toml|ini|cfg|conf|xml|html?|css|[cm]?[jt]sx?|py|rs|go|java|kt|cs?|cpp|h|hpp|lua|php|rb|sh|bat|ps1|sql|diff|patch)$/i;

export const copyFileContents = definePhoenixPlugin({
    name: "CopyFileContents",
    description: "Adds a 'Copy File Contents' button to messages with a text file that arrived while Discord was open",
    authors: [Devs.Obsidian, Devs.Nuckyz],
    ...remembersMessages,
    setup: () => [
        addCopy("Copy File Contents", "Copy", ({ attachments }) => {
            const file = attachments?.find(({ content_type, filename, size }) =>
                (size ?? 0) <= MAX_FILE_SIZE && (textTypeRegex.test(content_type ?? "") || textFileRegex.test(filename ?? ""))
            );
            return file && (async () => {
                // The error has the link, which shouldn't end up in the log
                const response = await phoenix.fetch(file.url).catch(() => { throw new Error("The file could not be downloaded"); });
                if (!response.ok) throw new Error(`Discord answered with status ${response.status}`);
                return response.text().replace(/^\uFEFF/, "");
            });
        })
    ]
});

const imageSearchSettings = definePluginSettings({
    engine: {
        type: OptionType.SELECT,
        description: "Search engine",
        options: [
            { label: "Google", value: "https://lens.google.com/uploadbyurl?url=", default: true },
            { label: "Yandex", value: "https://yandex.com/images/search?rpt=imageview&url=" },
            { label: "SauceNAO", value: "https://saucenao.com/search.php?url=" },
            { label: "IQDB", value: "https://iqdb.org/?url=" },
            { label: "Bing", value: "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:" },
            { label: "TinEye", value: "https://www.tineye.com/search?url=" },
            { label: "ImgOps", value: "https://imgops.com/start?url=" }
        ]
    }
});

export const reverseImageSearch = definePhoenixPlugin({
    name: "ReverseImageSearch",
    description: "Adds a 'Copy Image Search URL' button to messages with an image that arrived while Discord was open. Open it in a browser to search",
    authors: [Devs.Ven, Devs.Nuckyz],
    settings: imageSearchSettings,
    ...remembersMessages,
    setup: () => [
        addCopy("Copy Image Search URL", "MagnifyingGlass", message => {
            const image = getImage(message);
            return image && imageSearchSettings.store.engine + encodeURIComponent(image.url);
        })
    ]
});
