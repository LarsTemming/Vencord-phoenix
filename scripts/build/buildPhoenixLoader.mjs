/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// @ts-check

import { execFileSync } from "child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, renameSync, rmSync } from "fs";
import { join, resolve } from "path";

const source = resolve(import.meta.dirname, "../../native/phoenix");
const output = resolve(import.meta.dirname, "../../dist/phoenix");

const targets = ["--lib", "--bins", ...process.argv.includes("--examples") ? ["--examples"] : []];
execFileSync("cargo", ["build", "--release", "--locked", ...targets], { cwd: source, stdio: "inherit" });

mkdirSync(output, { recursive: true });
for (const file of ["vencord-phoenix.exe", "vencord-phoenix-settings.exe", "vencord_core.dll"]) {
    // Windows can't replace files that are in use, but it can rename them
    if (existsSync(join(output, file))) renameSync(join(output, file), join(output, `${file}.${Date.now()}.old`));
    copyFileSync(join(source, "target/release", file), join(output, file));
}

for (const file of readdirSync(output).filter(name => name.endsWith(".old"))) {
    try {
        rmSync(join(output, file));
    } catch {
        // Still in use, so a later build removes it
    }
}
