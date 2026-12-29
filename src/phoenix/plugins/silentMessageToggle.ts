/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { editJson } from "../json";
import { ComposerButton, definePhoenixPlugin } from "../runtime";

const YELLOW = 0xFFF0B232;
const SUPPRESS_NOTIFICATIONS = 1 << 12;
const ICON = '<svg viewBox="0 0 24 24"><path fill="currentColor" d="M12 2a7 7 0 0 0-7 7v5l-2 3v1h18v-1l-2-3V9a7 7 0 0 0-7-7ZM9 20a3 3 0 0 0 6 0H9Z"/></svg>';

const settings = definePluginSettings({
    persistState: {
        type: OptionType.BOOLEAN,
        description: "Whether to persist the state of the silent message toggle when changing channels",
        default: false,
        hidden: !phoenix.ui
    },
    autoDisable: {
        type: OptionType.BOOLEAN,
        description: "Automatically disable the silent message toggle again after sending one",
        default: true,
        hidden: !phoenix.ui
    }
});

const silence = (body: string) =>
    editJson(body, message => { message.flags = (message.flags ?? 0) | SUPPRESS_NOTIFICATIONS; });

let button: ComposerButton;
let enabled = false;
let enabledIn: string | null = null;

function setEnabled(value: boolean, channelId: string | null = null) {
    enabled = value;
    enabledIn = channelId;
    button.update({
        label: enabled ? "Disable Silent Message" : "Enable Silent Message",
        tint: enabled ? YELLOW : null
    });
}

export default definePhoenixPlugin({
    name: "SilentMessageToggle",
    description: phoenix.ui
        ? "Adds a button to the chat bar to toggle sending a silent message."
        : "Sends all your messages silently, so without notifying anyone, while this is on.",
    authors: [Devs.Nuckyz, Devs.CatNoir],
    settings,

    setup() {
        // Without a button, the switch of the plugin itself is the toggle
        if (!phoenix.ui) {
            return [
                phoenix.discord.onRequest({ method: "POST", pathSuffix: "/messages" }, req => {
                    if (req.body) return { body: silence(req.body) };
                })
            ];
        }

        enabled = false;
        button = phoenix.ui.addComposerButton({
            icon: ICON,
            label: "Enable Silent Message",
            onPress: ctx => setEnabled(!enabled, ctx.channelId)
        });

        return [
            button,
            phoenix.discord.onRequest({ method: "POST", pathSuffix: "/messages" }, req => {
                if (!enabled || !req.body) return;

                if (!settings.store.persistState && req.path !== `/channels/${enabledIn}/messages`) {
                    setEnabled(false);
                    return;
                }

                const body = silence(req.body);
                if (settings.store.autoDisable) setEnabled(false);
                return { body };
            })
        ];
    }
});
