/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { OptionType } from "@utils/types";

import { editJson } from "../json";
import { definePhoenixPlugin } from "../runtime";

const enum Methods {
    Random,
    Consistent,
    Timestamp,
}

const SPOILER_PREFIX = "SPOILER_";
const tarExtMatcher = /\.tar\.\w+$/;

const settings = definePluginSettings({
    method: {
        description: "Anonymising method",
        type: OptionType.SELECT,
        options: [
            { label: "Random Characters", value: Methods.Random, default: true },
            { label: "Consistent", value: Methods.Consistent },
            { label: "Timestamp", value: Methods.Timestamp },
        ],
    },
    randomisedLength: {
        description: "Random characters length",
        type: OptionType.NUMBER,
        default: 7,
        min: 1,
        max: 64
    },
    consistent: {
        description: "Consistent filename",
        type: OptionType.STRING,
        default: "image"
    }
});

function anonymise(fileName: string) {
    const prefix = fileName.startsWith(SPOILER_PREFIX) ? SPOILER_PREFIX : "";
    const extIdx = tarExtMatcher.exec(fileName)?.index ?? fileName.lastIndexOf(".");
    const ext = extIdx !== -1 ? fileName.slice(extIdx) : "";

    const getName = () => {
        switch (settings.store.method) {
            case Methods.Consistent:
                return settings.store.consistent;
            case Methods.Timestamp:
                return Date.now();
            default: {
                const chars = "0123456789bdfhjkmnpqrstvwxz";
                return Array.from(
                    { length: settings.store.randomisedLength },
                    () => chars[Math.floor(Math.random() * chars.length)]
                ).join("");
            }
        }
    };
    return `${prefix}${getName()}${ext}`;
}

interface File {
    filename?: unknown;
    /** Only new files have this, and not the ones that stay when you edit a message */
    uploaded_filename?: string;
    /** Only voice messages have this, and those always have the same name */
    waveform?: string;
}

function anonymiseAll(files: unknown, isNew: (file: File) => boolean) {
    if (!Array.isArray(files)) return;
    for (const file of files) {
        if (typeof file?.filename === "string" && isNew(file)) file.filename = anonymise(file.filename);
    }
}

export default definePhoenixPlugin({
    name: "AnonymiseFileNames",
    description: "Anonymise uploaded file names",
    authors: [Devs.fawn],
    settings,

    setup: () => [
        // Phoenix first asks where to upload its files to, and then sends the message with their names again
        phoenix.discord.onRequest({ method: "POST", pathPrefix: "/channels/", pathSuffix: "/attachments" }, ({ body }) => {
            if (body) return { body: editJson(body, ({ files }) => anonymiseAll(files, () => true)) };
        }),
        phoenix.discord.onRequest({ pathPrefix: "/channels/" }, ({ body }) => {
            if (!body.includes('"uploaded_filename"')) return;

            return {
                body: editJson(body, ({ attachments, message }) => {
                    const isNew = (file: File) => !!file.uploaded_filename && !file.waveform;
                    anonymiseAll(attachments, isNew);
                    // Posts in forums have their message inside
                    anonymiseAll(message?.attachments, isNew);
                })
            };
        })
    ]
});
