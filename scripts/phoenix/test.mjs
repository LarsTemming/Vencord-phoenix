/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { readFileSync } from "fs";
import { resolve } from "path";
import { createContext, runInContext } from "vm";

// A new context only has the ECMAScript standard library, like the QuickJS engine that runs plugins in Phoenix
const context = createContext({});

for (const file of ["mockRuntime.js", "../../dist/phoenix/vencord.js", "scenarios.js"]) {
    const path = resolve(import.meta.dirname, file);
    runInContext(readFileSync(path, "utf-8"), context, { filename: path });
}

const { total, failures } = JSON.parse(await runInContext("runScenarios()", context));

for (const failure of failures) console.error(`✗ ${failure}`);
console.log(`${total - failures.length} of ${total} Phoenix scenarios passed`);

process.exitCode = failures.length ? 1 : 0;
