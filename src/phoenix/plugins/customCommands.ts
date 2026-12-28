/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { ApplicationCommandInputType, ApplicationCommandOptionType, findOption, registerCommand, sendBotMessage, unregisterCommand } from "@api/Commands";
import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { sendMessage } from "@utils/discord";
import { OptionType } from "@utils/types";

import { toCommandName } from "../compat/Commands";
import { definePhoenixPlugin } from "../runtime";

const settings = definePluginSettings({
    tagsList: {
        type: OptionType.CUSTOM,
        default: {} as Record<string, string>
    }
});

const ArgumentRegex = /{{(.+?)}}/g;

function parseArgument(text: string) {
    const [name, defaultValue] = text.split("=").map(s => s.trim());
    return { name: toCommandName(name), defaultValue };
}

function registerTag(name: string, message: string) {
    const args = new Map<string, string | undefined>();
    for (const [, text] of message.matchAll(ArgumentRegex)) {
        const { name, defaultValue } = parseArgument(text);
        if (name && !args.has(name)) args.set(name, defaultValue);
    }

    registerCommand({
        name,
        description: name,
        inputType: ApplicationCommandInputType.BUILT_IN,
        options: [...args]
            // Discord wants required options first
            .sort(([, a], [, b]) => Number(a !== undefined) - Number(b !== undefined))
            .map(([name, defaultValue]) => ({
                name,
                description: name,
                type: ApplicationCommandOptionType.STRING,
                required: defaultValue === undefined
            })),
        execute: (options, { channel }) => sendMessage(channel.id, {
            content: message
                .replace(ArgumentRegex, (match, text: string) => {
                    const { name, defaultValue } = parseArgument(text);
                    return findOption<string>(options, name) ?? defaultValue ?? match;
                })
                .replaceAll("\\n", "\n")
        })
    }, "CustomCommands");
}

function createTag(name: string, message: string) {
    registerTag(name, message);
    settings.store.tagsList = { ...settings.store.tagsList, [name]: message };
    return `Successfully created the tag **${name}**!`;
}

function deleteTag(name: string) {
    const { [name]: deleted, ...rest } = settings.store.tagsList;
    if (deleted === undefined) return `A Tag with the name **${name}** does not exist!`;

    unregisterCommand(name);
    settings.store.tagsList = rest;
    return `Successfully deleted the tag **${name}**!`;
}

const listTags = () =>
    Object.entries(settings.store.tagsList).map(([name, message]) => `\`${name}\`: ${message.slice(0, 72)}`).join("\n")
    || "Woops! There are no tags yet, use `/tags create` to create one!";

const tagName = {
    name: "tag-name",
    description: "The name of the tag",
    type: ApplicationCommandOptionType.STRING,
    required: true
};

export default definePhoenixPlugin({
    name: "CustomCommands",
    description: "Allows you to create custom slash commands / tags. Use {{name}} or {{name=default}} in a tag for arguments",
    authors: [Devs.Ven, Devs.Luna],
    settings,

    start() {
        for (const [name, message] of Object.entries(settings.store.tagsList)) registerTag(name, message);
    },

    stop() {
        for (const name of Object.keys(settings.store.tagsList)) unregisterCommand(name);
    },

    commands: [{
        name: "tags",
        description: "Manage all custom commands",
        inputType: ApplicationCommandInputType.BUILT_IN,
        options: [
            {
                name: "create",
                description: "Create a new tag",
                type: ApplicationCommandOptionType.SUB_COMMAND,
                options: [tagName, {
                    name: "message",
                    description: "The message this tag sends",
                    type: ApplicationCommandOptionType.STRING,
                    required: true
                }]
            },
            {
                name: "list",
                description: "List all your tags",
                type: ApplicationCommandOptionType.SUB_COMMAND
            },
            {
                name: "delete",
                description: "Remove a tag by name",
                type: ApplicationCommandOptionType.SUB_COMMAND,
                options: [tagName]
            }
        ],
        execute([{ name: action, options }], { channel }) {
            const name = toCommandName(findOption(options, "tag-name", ""));

            sendBotMessage(channel.id, {
                content: action === "create"
                    ? createTag(name, findOption(options, "message", ""))
                    : action === "delete" ? deleteTag(name) : listTags()
            });
        }
    }]
});
