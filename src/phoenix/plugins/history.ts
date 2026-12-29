/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { LoadedMessages, PhoenixMessage } from "../runtime";

/** A `before` hook that changes messages of the channel history like single messages */
export const changesEach = (change: (message: PhoenixMessage) => PhoenixMessage | undefined) =>
    ({ messages }: LoadedMessages): LoadedMessages | undefined => {
        const changed = messages.map(change);
        if (changed.some(Boolean)) return { messages: changed.map((message, i) => message ?? messages[i]) };
    };
