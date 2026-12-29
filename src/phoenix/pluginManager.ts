/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { MessageObject } from "@api/MessageEvents";
import { Logger } from "@utils/Logger";

import { registerCommand, unregisterCommand } from "./compat/Commands";
import { buildSettingsSchema, registerSettings } from "./compat/Settings";
import { editJson } from "./json";
import type { Cleanup, PhoenixPlugin } from "./runtime";

const logger = new Logger("PluginManager");

const running = new Map<PhoenixPlugin, Cleanup[]>();

function attempt(plugin: PhoenixPlugin, action: string, run: () => unknown) {
    const onError = (e: unknown) => logger.error(`${plugin.name}: failed to ${action}`, e);

    try {
        const result = run();
        if (result instanceof Promise) result.catch(onError);
    } catch (e) {
        onError(e);
    }
}

export function startPlugin(plugin: PhoenixPlugin) {
    if (running.has(plugin)) return;

    const removers: Cleanup[] = [];
    running.set(plugin, removers);

    attempt(plugin, "start", () => plugin.start?.());
    attempt(plugin, "set up", () => { removers.push(...plugin.setup?.() ?? []); });
    for (const command of phoenix.commands ? plugin.commands ?? [] : []) {
        attempt(plugin, `register /${command.name}`, () => registerCommand(command, plugin.name));
    }
}

export function stopPlugin(plugin: PhoenixPlugin) {
    const removers = running.get(plugin);
    if (!removers) return;

    running.delete(plugin);

    for (const command of plugin.commands ?? []) unregisterCommand(command.name);
    for (const remove of removers) attempt(plugin, "clean up", () => remove?.());
    attempt(plugin, "stop", () => plugin.stop?.());
}

function handleSend(content: string, channelId: string | null) {
    const message: MessageObject = { content, validNonShortcutEmojis: [], invalidEmojis: [], tts: false };
    let cancel = false;

    for (const plugin of running.keys()) {
        attempt(plugin, "handle a sent message", () => {
            const result = plugin.onBeforeMessageSend?.(channelId ?? "", message, { location: "phoenix" }, {} as any);
            // The runtime sends the message without waiting for promises
            if (result && "then" in result) throw new Error("asynchronous send listeners are not supported on Phoenix");
            if (result?.cancel) cancel = true;
        });
    }

    if (cancel) return false;
    if (message.content !== content) return message.content;
}

async function handleEdit(path: string, body: string) {
    const match = /^\/channels\/(\d+)\/messages\/(\d+)$/.exec(path);
    const content = match && body && JSON.parse(body).content;
    if (typeof content !== "string") return;

    const message: MessageObject = { content, validNonShortcutEmojis: [], invalidEmojis: [], tts: false };

    for (const plugin of running.keys()) {
        try {
            const result = await plugin.onBeforeMessageEdit?.(match![1], match![2], message);
            if (result?.cancel) return false;
        } catch (e) {
            logger.error(`${plugin.name}: failed to handle an edited message`, e);
        }
    }

    if (message.content !== content) return { body: editJson(body, value => { value.content = message.content; }) };
}

function registerGatewayHooks(plugin: PhoenixPlugin) {
    for (const [name, hooks] of Object.entries(plugin.gateway ?? {})) {
        const event = phoenix.gateway[name];
        if (!event) {
            // Plugins that use it still work for new messages
            if (name === "messagesLoaded") continue;
            logger.warn(`${plugin.name}: this Phoenix build has no ${name} event`);
            continue;
        }

        // The runtime can't remove single gateway hooks, so they stay registered and check whether the plugin runs
        phoenix.hook(event, {
            before: payload => running.has(plugin) ? hooks.before?.(payload) : undefined,
            after(payload, ok) {
                if (running.has(plugin)) hooks.after?.(payload, ok);
            }
        });
    }
}

export function initPlugins(plugins: PhoenixPlugin[]) {
    const schema: Record<string, object> = {};

    for (const plugin of plugins) {
        if (!plugin.required) {
            schema[plugin.name] = {
                type: "switch",
                title: plugin.name,
                description: plugin.description,
                default: plugin.enabledByDefault ?? false,
                onChange: (enabled: boolean) => enabled ? startPlugin(plugin) : stopPlugin(plugin)
            };
        }
        if (plugin.settings) Object.assign(schema, buildSettingsSchema(plugin.name, plugin.settings));
    }

    const settings = registerSettings(schema);

    for (const plugin of plugins) if (plugin.changesContent) registerGatewayHooks(plugin);
    for (const plugin of plugins) if (!plugin.changesContent) registerGatewayHooks(plugin);
    phoenix.messages.onSend((text, ctx) => handleSend(text, ctx.channelId));
    phoenix.discord.onRequest({ method: "PATCH", pathIncludes: "/messages/" }, req => handleEdit(req.path, req.body));
    phoenix.onUnload(() => [...running.keys()].forEach(stopPlugin));

    for (const plugin of plugins) {
        if (plugin.required || settings[plugin.name]) startPlugin(plugin);
    }

    logger.info(`Started ${running.size} of ${plugins.length} plugins`);
}
