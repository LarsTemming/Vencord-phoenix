/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { definePhoenixPlugin } from "../runtime";

const settings = definePluginSettings({
    prefix: {
        type: OptionType.STRING,
        description: "What a message has to start with to use a command",
        default: "!"
    },
    tags: {
        type: OptionType.STRING,
        description: "One command per line, written as: name => message. Use {{argument}} or {{argument=default}} for arguments, and \\n for a new line",
        default: "",
        multiline: true
    }
});

const ArgumentRegex = /{{(.+?)}}/g;

function parseArgument(text: string) {
    const [name, defaultValue] = text.split("=").map(s => s.trim());
    return { name, defaultValue };
}

function findTag(name: string) {
    for (const line of settings.store.tags.split("\n")) {
        const separator = line.indexOf("=>");
        if (separator !== -1 && line.slice(0, separator).trim().toLowerCase() === name.toLowerCase())
            return line.slice(separator + 2).trim();
    }
}

/** Reads one value per argument, which can be "in quotes". The last argument gets everything that is left */
function readValues(names: string[], text: string) {
    const values = new Map<string, string>();
    names.forEach((name, i) => {
        text = text.trim();
        const isLast = i === names.length - 1;
        const match = (isLast ? /^"([^"]*)"$|^[^]+$/ : /^"([^"]*)"|^\S+/).exec(text);
        if (!match) return;

        values.set(name, match[1] ?? match[0]);
        text = text.slice(match[0].length);
    });
    return values;
}

function runTag(content: string) {
    const { prefix } = settings.store;
    const [, name, text] = /^(\S+)([^]*)$/.exec(content.startsWith(prefix) ? content.slice(prefix.length) : "") ?? [];
    const message = name && findTag(name);
    if (!message) return;

    const args = new Map<string, string | undefined>();
    for (const [, argument] of message.matchAll(ArgumentRegex)) {
        const { name, defaultValue } = parseArgument(argument);
        if (!args.has(name)) args.set(name, defaultValue);
    }
    // Same order as the slash commands of regular Vencord: the ones without a default come first
    const names = [...args.keys()].sort((a, b) => Number(args.get(a) !== undefined) - Number(args.get(b) !== undefined));
    const values = readValues(names, text);

    // Too much or too little text, so this is probably just a message
    if (!names.length && text.trim()) return;
    if (names.some(name => (values.get(name) ?? args.get(name)) === undefined)) return;

    return message
        .replaceAll("\\n", "\n")
        .replace(ArgumentRegex, (_, argument: string) => {
            const { name } = parseArgument(argument);
            return values.get(name) ?? args.get(name)!;
        });
}

export default definePhoenixPlugin({
    name: "CustomCommands",
    description: "Allows you to create custom commands / tags. Send !name to send the message you chose for it",
    authors: [Devs.Ven, Devs.Luna],
    settings,

    onBeforeMessageSend(_, message) {
        message.content = runTag(message.content) ?? message.content;
    }
});
