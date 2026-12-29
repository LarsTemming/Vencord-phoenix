/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { GoogleLanguages } from "@plugins/translate/languages";
import { Devs } from "@utils/constants";
import { Logger } from "@utils/Logger";
import { OptionType } from "@utils/types";

import { definePhoenixPlugin } from "../runtime";

const logger = new Logger("Translate");

const settings = definePluginSettings({
    receivedOutput: {
        type: OptionType.SELECT,
        description: "Language that messages should be translated to",
        options: [
            { label: "Same as Discord", value: "", default: true },
            ...Object.entries(GoogleLanguages)
                .filter(([value]) => value !== "auto")
                .map(([value, label]) => ({ label, value }))
        ]
    }
});

// The same service as the regular plugin
async function googleTranslate(text: string, targetLanguage: string) {
    const query = Object.entries({
        "params.client": "gtx",
        "dataTypes": "TRANSLATION",
        "key": "AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA", // some google API key
        "query.sourceLanguage": "auto",
        "query.targetLanguage": targetLanguage,
        "query.text": text
    }).map(([key, value]) => `${key}=${encodeURIComponent(value)}`).join("&");

    let response: Awaited<ReturnType<typeof phoenix.fetch>>;
    try {
        response = await phoenix.fetch(`https://translate-pa.googleapis.com/v1/translate?${query}`);
    } catch {
        // The error has the address, and with that the message, which doesn't belong in the log
        throw new Error("Google Translate can't be reached");
    }
    if (!response.ok) throw new Error(`Google Translate answered with status ${response.status}`);

    const { translation } = response.json<{ translation?: string; }>();
    if (!translation) throw new Error("Google Translate didn't answer with a translation");
    return translation;
}

export default definePhoenixPlugin({
    name: "Translate",
    description: "Translate messages with Google Translate",
    authors: [Devs.Ven, Devs.AshtonMemer],
    settings,
    setup: () => [
        phoenix.translateMessages!(async (text, language) => {
            try {
                return await googleTranslate(text, settings.store.receivedOutput || language);
            } catch (e) {
                logger.error("Could not translate a message", e);
                // Phoenix has no place for errors from here, and says that the message was translated
                return `${text}\n-# Could not translate this: ${(e as Error).message}. Revert the translation to try again.`;
            }
        })
    ]
});
