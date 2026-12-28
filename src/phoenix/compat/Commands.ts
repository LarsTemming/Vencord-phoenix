/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { VencordCommand } from "@api/Commands/types";
import { Logger } from "@utils/Logger";
import type { CommandArgument, CommandOption, CommandReturnValue } from "@vencord/discord-types";
import { ApplicationCommandInputType, ApplicationCommandOptionType } from "@vencord/discord-types/enums";

import type { Remover, RuntimeCommandContext, RuntimeCommandOption } from "../runtime";
import { sendMessage } from "./discord";

export { ApplicationCommandInputType, ApplicationCommandOptionType };

const logger = new Logger("Commands");
const registered = new Map<string, Remover>();

const OptionTypes: Partial<Record<ApplicationCommandOptionType, string>> = {
    [ApplicationCommandOptionType.STRING]: "text",
    [ApplicationCommandOptionType.INTEGER]: "integer",
    [ApplicationCommandOptionType.BOOLEAN]: "boolean",
    [ApplicationCommandOptionType.USER]: "user",
    [ApplicationCommandOptionType.CHANNEL]: "channel",
    [ApplicationCommandOptionType.ROLE]: "role",
    [ApplicationCommandOptionType.MENTIONABLE]: "mentionable",
    [ApplicationCommandOptionType.NUMBER]: "number",
    [ApplicationCommandOptionType.ATTACHMENT]: "attachment"
};

export const OptionalMessageOption: CommandOption = {
    name: "message",
    description: "Your message",
    type: ApplicationCommandOptionType.STRING,
    required: false
};
export const RequiredMessageOption: CommandOption = { ...OptionalMessageOption, required: true };

export function findOption<T>(args: CommandArgument[], name: string): T & {} | undefined;
export function findOption<T>(args: CommandArgument[], name: string, fallbackValue: T): T & {};
export function findOption(args: CommandArgument[], name: string, fallbackValue?: any) {
    return (args.find(a => a.name === name)?.value ?? fallbackValue) as any;
}

export function sendBotMessage(channelId: string, message: { content?: string; embeds?: any[]; author?: { username?: string; }; }) {
    phoenix.messages.addLocal(channelId, message.content ?? "", {
        author: message.author?.username ?? "Vencord",
        embeds: message.embeds
    });
}

/** Phoenix command names can't contain spaces or uppercase letters */
export const toCommandName = (name: string) => name.trim().toLowerCase().replace(/\s+/g, "-").slice(0, 32);

const toRuntimeOption = (option: CommandOption): RuntimeCommandOption => ({
    name: option.name,
    description: option.description,
    type: OptionTypes[option.type],
    required: option.required,
    choices: option.choices?.map(({ name, value }) => ({ name, value }))
});

const toArguments = (options: CommandOption[] | undefined, values: Record<string, any> = {}) =>
    (options ?? [])
        .filter(({ name }) => values[name] !== undefined)
        .map(({ name, type }) => ({ name, type, value: values[name] }) as CommandArgument);

async function runCommand(command: VencordCommand, args: CommandArgument[], channelId: string) {
    try {
        const result = await command.execute(args, { channel: { id: channelId } as any }) as CommandReturnValue | undefined;
        if (result?.content) await sendMessage(channelId, result);
    } catch (e) {
        logger.error(`Failed to execute /${command.name}`, e);
        sendBotMessage(channelId, { content: `An error occurred while executing \`/${command.name}\`: ${e}` });
    }
}

export function registerCommand(command: VencordCommand, plugin: string) {
    const name = toCommandName(command.name);
    if (phoenix.commands!.list().some(c => c.name === name)) throw new Error(`Command '${name}' already exists.`);

    const subCommands = command.options?.filter(o => o.type === ApplicationCommandOptionType.SUB_COMMAND) ?? [];

    registered.set(name, phoenix.commands!.register({
        name,
        description: `${command.description} (${plugin})`,
        ...(subCommands.length
            ? { subcommands: subCommands.map(o => ({ name: o.name, description: o.description, options: o.options?.map(toRuntimeOption) })) }
            : { options: command.options?.map(toRuntimeOption) }),

        execute(_text: string, ctx: RuntimeCommandContext) {
            if (!ctx.channelId) return;

            const subCommand = subCommands.find(o => o.name === ctx.subcommand?.[0]);
            const args = subCommand
                ? [{ name: subCommand.name, type: subCommand.type, options: toArguments(subCommand.options, ctx.options) } as CommandArgument]
                : toArguments(command.options, ctx.options);

            runCommand(command, args, ctx.channelId);
        }
    }));
}

export function unregisterCommand(name: string) {
    const id = toCommandName(name);
    registered.get(id)?.();
    return registered.delete(id);
}
