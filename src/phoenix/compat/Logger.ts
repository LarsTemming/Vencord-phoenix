/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

/** Replaces @utils/Logger, whose console styling Phoenix cannot display */
export class Logger {
    constructor(public name: string, public color = "white") { }

    private write(level: "debug" | "info" | "warn" | "error", args: unknown[]) {
        phoenix.log[level](`[${this.name}]`, ...args.map(arg => arg instanceof Error ? `${arg}\n${arg.stack ?? ""}` : arg));
    }

    log(...args: unknown[]) { this.write("info", args); }
    info(...args: unknown[]) { this.write("info", args); }
    warn(...args: unknown[]) { this.write("warn", args); }
    error(...args: unknown[]) { this.write("error", args); }
    debug(...args: unknown[]) { this.write("debug", args); }
}
