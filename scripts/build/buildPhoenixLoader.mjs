/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { execFileSync } from "child_process";
import { copyFileSync, mkdirSync } from "fs";
import { join, resolve } from "path";

const source = resolve(import.meta.dirname, "../../native/phoenix");
const output = resolve(import.meta.dirname, "../../dist/phoenix");

const targets = ["--lib", "--bins", ...process.argv.includes("--examples") ? ["--examples"] : []];
execFileSync("cargo", ["build", "--release", "--locked", ...targets], { cwd: source, stdio: "inherit" });

mkdirSync(output, { recursive: true });
for (const file of ["vencord-phoenix.exe", "vencord_core.dll"]) {
    // Fails while Discord runs with Vencord, because Windows locks the library
    copyFileSync(join(source, "target/release", file), join(output, file));
}
