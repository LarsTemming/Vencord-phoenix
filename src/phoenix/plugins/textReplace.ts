/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { Logger } from "@utils/Logger";
import { OptionType } from "@utils/types";

import { definePhoenixPlugin } from "../runtime";

const settings = definePluginSettings({
    rules: {
        type: OptionType.STRING,
        description: "One rule per line, written as: find => replace. Use /pattern/flags => replace for regular expressions, and \\n for a new line",
        default: "",
        multiline: true
    }
});

function applyRule(content: string, line: string) {
    const separator = line.indexOf("=>");
    if (separator === -1) return content;

    const find = line.slice(0, separator).trim();
    const replace = line.slice(separator + 2).trim().replaceAll("\\n", "\n");
    if (!find) return content;

    const regex = /^\/(.+)\/([a-z]*)$/.exec(find);
    return regex
        ? content.replace(new RegExp(regex[1], regex[2]), replace)
        : content.replaceAll(find, () => replace);
}

export default definePhoenixPlugin({
    name: "TextReplace",
    description: "Replace text in your messages",
    authors: [Devs.AutumnVN, Devs.TheKodeToad],
    settings,

    onBeforeMessageSend(_, message) {
        for (const line of settings.store.rules.split("\n")) {
            try {
                message.content = applyRule(message.content, line);
            } catch {
                new Logger("TextReplace").error(`Invalid rule: ${line}`);
            }
        }
    }
});
