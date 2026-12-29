/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { build, context } from "esbuild";
import { readFileSync, writeFileSync } from "fs";
import { resolve } from "path";
import { createContext, runInContext } from "vm";

import { gitHash, IS_DEV, VERSION, watch } from "./common.mjs";

const compat = file => resolve(import.meta.dirname, "../../src/phoenix/compat", file);

const Replacements = {
    "@api/Commands": compat("Commands.ts"),
    "@api/Settings": compat("Settings.ts"),
    "@utils/discord": compat("discord.ts"),
    "@utils/Logger": compat("Logger.ts"),
    "@webpack": compat("webpack.ts")
};

/**
 * Swaps the modules that depend on Discord's web app for their Phoenix versions, and fails the build
 * if a plugin needs one that has no Phoenix version
 * @type {import("esbuild").Plugin}
 */
const phoenixCompatPlugin = {
    name: "phoenix-compat",
    setup(build) {
        build.onResolve({ filter: /^@(api|components|debug|main|utils|webpack)(\/|$)/ }, ({ path }) => {
            if (path in Replacements) return { path: Replacements[path] };
            if (path === "@utils/constants" || path === "@utils/types") return;

            return { errors: [{ text: `${path} is not available on Phoenix` }] };
        });
    }
};

/** @type {import("esbuild").BuildOptions} */
const options = {
    entryPoints: ["src/phoenix/index.ts"],
    outfile: "dist/phoenix/vencord.js",
    bundle: true,
    format: "iife",
    target: "es2023",
    minifySyntax: true,
    legalComments: "none",
    logLevel: "info",
    plugins: [phoenixCompatPlugin],
    banner: {
        js: `// Vencord ${VERSION} ${gitHash}${IS_DEV ? " (dev)" : ""} for Discord Phoenix, GPL-3.0-or-later`
    }
};

/** Lists the plugins and their settings for the settings window, by starting Vencord without Discord */
function writePluginList() {
    let schema = {};
    const ignore = () => { };
    const phoenix = {
        // The parts that the loader has, see host.js
        gateway: Object.fromEntries(["messageCreate", "messageUpdate", "messageDelete", "messageDeleteBulk", "messageAck", "messagesLoaded"].map(name => [name, {}])),
        hook: ignore,
        onUnload: ignore,
        log: { debug: ignore, info: ignore, warn: console.warn, error: console.error },
        storage: { get: ignore, set: ignore },
        settings: { define: definition => { schema = definition; return {}; } },
        messages: { onSend: ignore },
        setActivity: ignore,
        messageButtons: { addCopy: ignore },
        showAllMessageButtons: ignore,
        disableCallIdle: ignore,
        hideCount: ignore,
        plainFolderIcons: ignore,
        translateMessages: ignore,
        discord: { onRequest: ignore }
    };
    runInContext(readFileSync("dist/phoenix/vencord.js", "utf-8"), createContext({ phoenix }));

    // Plugins that are always on only have settings
    const names = new Set(Object.keys(schema).map(key => key.split("_", 1)[0]));
    const help = JSON.parse(readFileSync("src/phoenix/pluginHelp.json", "utf-8"));
    const mismatch = [...names].filter(name => !help[name]).concat(Object.keys(help).filter(name => !names.has(name)));
    if (mismatch.length) throw new Error(`pluginHelp.json has to explain exactly the plugins that are listed, check: ${mismatch.join(", ")}`);

    const plugins = [...names].map(name => ({
        name,
        description: schema[name]?.description,
        help: help[name],
        default: schema[name]?.default,
        required: !schema[name],
        settings: Object.entries(schema)
            .filter(([key]) => key.startsWith(`${name}_`))
            .map(([key, setting]) => ({ key, ...setting, title: setting.title.replace(`${name}: `, "") }))
    }));
    writeFileSync("dist/phoenix/plugins.json", JSON.stringify(plugins, null, 4));
}

if (watch) await (await context(options)).watch();
else {
    await build(options);
    writePluginList();
}
