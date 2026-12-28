/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { ApplicationCommandInputType, ApplicationCommandOptionType, findOption, sendBotMessage } from "@api/Commands";
import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { ComposerButton, definePhoenixPlugin } from "../runtime";

const RED = 0xFFF23F43;
const ICON = '<svg viewBox="0 0 24 24"><path fill="currentColor" d="M4 5h16v14H4V5Zm2 3v2h2V8H6Zm5 0v2h2V8h-2Zm5 0v2h2V8h-2ZM8 14v2h8v-2H8Z"/></svg>';

let button: ComposerButton | undefined;

const settings = definePluginSettings({
    showIcon: {
        type: OptionType.BOOLEAN,
        description: "Show an icon for toggling the plugin",
        default: false,
        restartNeeded: true,
        hidden: !phoenix.ui
    },
    isEnabled: {
        type: OptionType.BOOLEAN,
        description: "Toggle functionality",
        default: true,
        onChange: () => updateButton()
    },
    showTypingIn: {
        type: OptionType.STRING,
        description: "Comma-separated list of channel IDs to always show typing in",
        default: ""
    }
});

const getButtonState = () => settings.store.isEnabled
    ? { label: "Disable Silent Typing", tint: RED }
    : { label: "Enable Silent Typing", tint: null };

const updateButton = () => button?.update(getButtonState());

function setEnabled(enabled: boolean) {
    settings.store.isEnabled = enabled;
    updateButton();
}

export default definePhoenixPlugin({
    name: "SilentTyping",
    description: "Hide that you are typing",
    authors: [Devs.Ven, Devs.Rini, Devs.ImBanana],
    settings,

    commands: [{
        name: "silenttype",
        description: "Toggle whether you're hiding that you're typing or not.",
        inputType: ApplicationCommandInputType.BUILT_IN,
        options: [{
            name: "value",
            description: "Whether to hide or not that you're typing (default is toggle)",
            required: false,
            type: ApplicationCommandOptionType.BOOLEAN
        }],
        execute(args, ctx) {
            setEnabled(findOption<boolean>(args, "value", !settings.store.isEnabled));
            sendBotMessage(ctx.channel.id, {
                content: settings.store.isEnabled ? "Silent typing enabled!" : "Silent typing disabled!"
            });
        }
    }],

    setup() {
        button = undefined;
        if (phoenix.ui && settings.store.showIcon) {
            button = phoenix.ui.addComposerButton({
                icon: ICON,
                label: "Silent Typing",
                onPress: () => setEnabled(!settings.store.isEnabled)
            });
            updateButton();
        }

        return [
            button,
            phoenix.discord.onRequest({ method: "POST", pathSuffix: "/typing" }, req => {
                const channelId = req.path.split("/")[2];
                if (settings.store.isEnabled && !settings.store.showTypingIn.includes(channelId))
                    return { response: { status: 204 } };
            })
        ];
    }
});
