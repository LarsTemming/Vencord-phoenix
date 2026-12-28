/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { DefinedSettings, OptionType, PluginSettingDef, SettingsChecks, SettingsDefinition } from "@utils/types";

let values: Record<string, any> = {};

const settingId = (plugin: string, key: string) => `${plugin}_${key}`;

// Settings that Phoenix can't display are kept in the runtime's storage instead
const isStored = (def: PluginSettingDef) =>
    def.type === OptionType.CUSTOM
    || def.type === OptionType.COMPONENT
    || def.type === OptionType.BIGINT
    || def.hidden === true;

function getDefault(def: PluginSettingDef) {
    return def.type === OptionType.SELECT
        ? (def.options.find(o => o.default) ?? def.options[0]).value
        : def.default;
}

function readSetting(plugin: string, key: string, def: PluginSettingDef) {
    if (isStored(def)) return phoenix.storage.get(settingId(plugin, key)) ?? getDefault(def);

    const value = values[settingId(plugin, key)];
    return def.type === OptionType.SELECT
        ? def.options.find(o => String(o.value) === value)?.value ?? getDefault(def)
        : value;
}

function writeSetting(plugin: string, key: string, def: PluginSettingDef, value: any) {
    if (isStored(def)) {
        phoenix.storage.set(settingId(plugin, key), value);
        return;
    }

    if (def.type === OptionType.STRING || def.type === OptionType.NUMBER)
        throw new Error(`${plugin}.${key}: Phoenix does not let plugins change text and number settings`);

    values[settingId(plugin, key)] = def.type === OptionType.SELECT ? String(value) : value;
}

export function definePluginSettings<
    Def extends SettingsDefinition,
    Checks extends SettingsChecks<Def>,
    PrivateSettings extends object = {}
>(def: Def, checks?: Checks) {
    for (const [key, check] of Object.entries(checks ?? {})) {
        Object.assign(def[key], check);
    }

    const store = new Proxy({} as any, {
        get: (_, key: string) => def[key] && readSetting(settings.pluginName, key, def[key]),
        set(_, key: string, value) {
            writeSetting(settings.pluginName, key, def[key], value);
            return true;
        }
    });

    const settings: DefinedSettings<Def, PrivateSettings> = {
        def,
        store,
        plain: store,
        use: () => store,
        pluginName: "",
        withPrivateSettings<T extends object>() {
            return this as unknown as DefinedSettings<Def, T>;
        }
    };

    return settings;
}

function toRuntimeSetting(plugin: string, key: string, def: Exclude<PluginSettingDef, { type: OptionType.CUSTOM | OptionType.COMPONENT; }>) {
    const base = {
        title: `${plugin}: ${def.displayName ?? key.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/^./, c => c.toUpperCase())}`,
        description: def.description,
        onChange(value: any) {
            def.onChange?.(def.type === OptionType.SELECT ? readSetting(plugin, key, def) : value);
            if (def.restartNeeded) phoenix.settings.requestRestart();
        }
    };

    switch (def.type) {
        case OptionType.BOOLEAN:
            return { ...base, type: "switch", default: def.default ?? false };
        case OptionType.SELECT:
            return {
                ...base,
                type: "select",
                options: def.options.map(o => ({ label: o.label, value: String(o.value) })),
                default: String(getDefault(def))
            };
        case OptionType.SLIDER:
            return { ...base, type: "slider", min: Math.min(...def.markers), max: Math.max(...def.markers), default: def.default };
        case OptionType.NUMBER:
            return {
                ...base,
                type: "number",
                default: def.default,
                ...(def.min != null && def.max != null && { min: def.min, max: def.max })
            };
        case OptionType.STRING:
            return { ...base, type: "text", multiline: def.multiline, default: def.default ?? "" };
        default:
            throw new Error(`${plugin}.${key}: unsupported setting type`);
    }
}

/** Creates the runtime settings page entries for one plugin */
export function buildSettingsSchema(plugin: string, settings: DefinedSettings) {
    settings.pluginName = plugin;

    return Object.fromEntries(
        Object.entries(settings.def)
            .filter(([, def]) => !isStored(def))
            .map(([key, def]) => [settingId(plugin, key), toRuntimeSetting(plugin, key, def as any)])
    );
}

/** The runtime expects a single definition, so this must be called once with the settings of all plugins */
export function registerSettings(schema: Record<string, object>) {
    values = phoenix.settings.define(schema);
    return values;
}

export function migratePluginSettings() { }
