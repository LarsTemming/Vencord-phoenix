/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { build, context } from "esbuild";
import { resolve } from "path";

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
    // The runtime reads the plugin's manifest from these lines, so they must stay at the top
    banner: {
        js: [
            "// @description Vencord for Discord Phoenix",
            `// @version ${VERSION}`,
            "// @author Vendicated and contributors",
            "// @platform desktop",
            "// @permissions gateway discord http messages",
            `// Vencord ${gitHash}${IS_DEV ? " (dev)" : ""}, GPL-3.0-or-later`
        ].join("\n")
    }
};

if (watch) await (await context(options)).watch();
else await build(options);
