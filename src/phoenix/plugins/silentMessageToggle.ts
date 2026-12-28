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
        default: false
    },
    autoDisable: {
        type: OptionType.BOOLEAN,
        description: "Automatically disable the silent message toggle again after sending one",
        default: true
    }
});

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
    description: "Adds a button to the chat bar to toggle sending a silent message.",
    authors: [Devs.Nuckyz, Devs.CatNoir],
    settings,

    setup() {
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

                const body = editJson(req.body, message => { message.flags = (message.flags ?? 0) | SUPPRESS_NOTIFICATIONS; });
                if (settings.store.autoDisable) setEnabled(false);
                return { body };
            })
        ];
    }
});
