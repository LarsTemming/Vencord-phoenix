/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// The `phoenix` object that src/phoenix is written against, see src/phoenix/runtime.ts. `ui` and `commands` are
// missing, because the loader has no hooks for those parts of Phoenix yet. `messageButtons`, `disableCallIdle`, `hideCount`,
// `plainFolderIcons` and `translateMessages` are there if it found them

(() => {
    const native = globalThis.__native;
    const parse = text => {
        try {
            return JSON.parse(text) ?? {};
        } catch (e) {
            if (text) native.log("error", `[Loader] Ignored a file with invalid JSON: ${e.message}`);
            return {};
        }
    };
    let savedSettings = parse(globalThis.__settings);
    const storage = parse(globalThis.__storage);
    const { __hasEvents: hasEvents, __hasHistory: hasHistory, __hasButtons: hasButtons, __hasShiftButtons: hasShiftButtons, __hasTimers: hasTimers, __hasCounts: hasCounts, __hasFolders: hasFolders, __hasTranslator: hasTranslator } = globalThis;
    for (const key of ["__native", "__settings", "__storage", "__hasEvents", "__hasHistory", "__hasButtons", "__hasShiftButtons", "__hasTimers", "__hasCounts", "__hasFolders", "__hasTranslator"]) delete globalThis[key];

    const format = value => {
        if (typeof value === "string") return value;
        if (value instanceof Error) return `${value.name}: ${value.message}\n${value.stack}`;
        return JSON.stringify(value) ?? String(value);
    };
    const log = level => (...args) => native.log(level, args.map(format).join(" "));

    let lastId = 0;
    const waiting = new Map();
    const wait = start => new Promise(resolve => {
        const id = ++lastId;
        waiting.set(id, resolve);
        start(id);
    });

    const addTo = (list, item) => {
        list.push(item);
        return () => {
            const index = list.indexOf(item);
            if (index !== -1) list.splice(index, 1);
        };
    };
    const sendHooks = [];
    const requestHooks = [];
    const copyButtons = [];
    const translators = [];

    const gateway = Object.fromEntries(Object.entries({
        ...hasEvents && {
            messageCreate: "MESSAGE_CREATE",
            messageUpdate: "MESSAGE_UPDATE",
            messageDelete: "MESSAGE_DELETE",
            messageDeleteBulk: "MESSAGE_DELETE_BULK",
            messageAck: "MESSAGE_ACK"
        },
        // Not an event from Discord. The loader makes it when Phoenix has downloaded older messages
        ...hasHistory && { messagesLoaded: "MESSAGES_LOADED" }
    }).map(([name, type]) => [name, { type, hooks: [] }]));

    /** Discord sends a message back with the nonce it was sent with, which shows who the current user is */
    const sentNonces = new Set();
    let currentUserId = null;

    const matches = (filter, method, path) => {
        const route = path.split("?", 1)[0];
        return (!filter.method || filter.method === method)
            && (!filter.pathPrefix || route.startsWith(filter.pathPrefix))
            && (!filter.pathSuffix || route.endsWith(filter.pathSuffix))
            && (!filter.pathIncludes || path.includes(filter.pathIncludes));
    };

    /** Large integers are kept as text while editing, because JavaScript would round them */
    const replaceContent = (body, content) => {
        const value = JSON.parse(body.replace(/"(?:[^"\\]|\\.)*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g, token =>
            /^-?\d{16,}$/.test(token) ? `"vc-bigint:${token}"` : token
        ));
        value.content = content;
        return JSON.stringify(value).replace(/"vc-bigint:(-?\d+)"/g, "$1");
    };

    function applySendHooks(method, path, body) {
        const match = method === "POST" && /^\/channels\/(\d+)\/messages$/.exec(path.split("?", 1)[0]);
        const message = match && body && JSON.parse(body);
        if (message?.nonce && gateway.messageCreate?.hooks.length) sentNonces.add(body.match(/"nonce":"?(-?\d+)/)?.[1]);
        const original = message?.content;
        if (typeof original !== "string" || !original) return body;

        let text = original;
        for (const hook of [...sendHooks]) {
            const result = hook(text, { channelId: match[1], currentUserId });
            if (result === false) return false;
            if (typeof result === "string") text = result;
        }
        return text === original ? body : replaceContent(body, text);
    }

    async function handleRequest(method, path, original) {
        let body = applySendHooks(method, path, original);
        if (body === false) return ["block"];

        for (const { filter, handler } of [...requestHooks]) {
            if (!matches(filter, method, path)) continue;
            try {
                const result = await handler({ method, path, body });
                if (result === false || result?.response) return ["block"];
                if (result?.body !== undefined) body = typeof result.body === "string" ? result.body : JSON.stringify(result.body);
            } catch (e) {
                log("error")(`[Loader] A plugin failed to handle ${method} ${path}`, e);
            }
        }
        return body === original ? ["send"] : ["replace", body];
    }

    /** Returns the type and payload to use in place of an event, or nothing to leave it alone */
    function applyEventHooks(event, payload) {
        let { type } = event;
        let isChanged = false;
        for (const { before } of [...event.hooks]) {
            const result = before?.(payload);
            if (result === false) throw new Error("the loader can't drop events");
            if (!result) continue;

            isChanged = true;
            if (result[replacedEvent]) {
                ({ event: { type }, payload } = result[replacedEvent]);
                break;
            }
            payload = result;
        }
        if (isChanged) return JSON.stringify({ t: type, d: payload });
    }
    const replacedEvent = Symbol("replacedEvent");

    let schema = {};
    const values = {};
    const hasValue = spec => "default" in spec || spec.type === "switch";
    const saveSettings = () => native.saveSettings(JSON.stringify({ ...savedSettings, ...values }, null, 4));

    globalThis.phoenix = {
        platform: "windows",
        gateway,
        hook(event, hooks) {
            event.hooks.push(hooks);
            native.subscribe(event.type);
        },
        replaceEvent: (event, payload) => ({ [replacedEvent]: { event, payload } }),
        here: () => ({ channelId: null, guildId: null, userId: currentUserId }),
        onUnload() { },
        sleep: ms => wait(id => native.sleep(id, ms)).then(() => { }),
        async fetch(url, { method, headers, body } = {}) {
            const isText = body === undefined || typeof body === "string";
            const init = { method, headers, body: isText ? body : JSON.stringify(body) };
            const { error, status, text } = await wait(id => native.fetch(id, url, JSON.stringify(init)));
            if (error) throw new Error(`Failed to fetch ${url}: ${error}`);

            return { status, ok: status >= 200 && status < 300, text: () => text, json: () => JSON.parse(text) };
        },
        log: { debug: log("debug"), info: log("info"), warn: log("warn"), error: log("error") },
        storage: {
            get: key => structuredCopy(storage[key]),
            set(key, value) {
                storage[key] = structuredCopy(value);
                native.saveStorage(JSON.stringify(storage));
            }
        },
        settings: {
            define(definition) {
                schema = definition;
                for (const [key, spec] of Object.entries(schema)) {
                    if (hasValue(spec)) values[key] = isValid(spec, savedSettings[key]) ? savedSettings[key] : spec.default ?? false;
                }
                saveSettings();

                return new Proxy(values, {
                    set(target, key, value) {
                        target[key] = value;
                        saveSettings();
                        return true;
                    }
                });
            },
            requestRestart: () => log("info")("[Loader] Restart Discord to apply this setting")
        },
        messages: { onSend: hook => addTo(sendHooks, hook) },
        setActivity(plugin, activity) {
            const { application_id = "", ...content } = activity ?? {};
            native.setActivity(plugin, application_id, activity && JSON.stringify(content));
        },
        ...hasTimers && {
            disableCallIdle(timer) {
                native.holdTimer(timer, true);
                return () => native.holdTimer(timer, false);
            }
        },
        ...hasCounts && {
            hideCount(count) {
                native.hideCount(count, true);
                return () => native.hideCount(count, false);
            }
        },
        ...hasShiftButtons && {
            showAllMessageButtons() {
                native.showAllButtons(true);
                return () => native.showAllButtons(false);
            }
        },
        ...hasFolders && {
            plainFolderIcons() {
                native.usePlainFolders(true);
                return () => native.usePlainFolders(false);
            }
        },
        ...hasTranslator && {
            translateMessages(translate) {
                const remove = addTo(translators, translate);
                native.setTranslating(true);
                return () => {
                    remove();
                    native.setTranslating(translators.length > 0);
                };
            }
        },
        ...hasButtons && { messageButtons: { addCopy: options => addTo(copyButtons, options) } },
        discord: { onRequest: (filter, handler) => addTo(requestHooks, { filter, handler }) }
    };

    function structuredCopy(value) {
        return value === undefined ? undefined : JSON.parse(JSON.stringify(value));
    }

    function isValid(spec, value) {
        if (spec.type === "select") return spec.options.some(option => option.value === value);
        if (spec.type === "slider" || spec.type === "number")
            return typeof value === "number" && value >= (spec.min ?? -Infinity) && value <= (spec.max ?? Infinity);
        return typeof value === (spec.type === "switch" ? "boolean" : "string");
    }

    globalThis.__host = {
        request(id, method, path, body) {
            handleRequest(method, path, body)
                .catch(e => {
                    log("error")(`[Loader] Could not handle ${method} ${path}`, e);
                    return ["send"];
                })
                .then(([action, newBody]) => native.reply(id, action, newBody));
        },
        event(id, type, payload) {
            const event = Object.values(gateway).find(event => event.type === type);
            const message = JSON.parse(payload);
            if (type === "MESSAGE_CREATE" && message.nonce && sentNonces.delete(String(message.nonce))) currentUserId = message.author.id;

            let result;
            try {
                result = applyEventHooks(event, message);
            } catch (e) {
                log("error")(`[Loader] A plugin failed to handle ${type}`, e);
            }
            native.reply(id, result ? "replace" : "send", result);

            for (const { after } of [...event.hooks]) {
                try {
                    after?.(message, true);
                } catch (e) {
                    log("error")(`[Loader] A plugin failed to handle ${type}`, e);
                }
            }
        },
        buttons(id, messageId) {
            const entries = copyButtons.flatMap(({ label, icon, text }) => {
                try {
                    return text(messageId) === undefined ? [] : [[label, icon]];
                } catch (e) {
                    log("error")(`[Loader] Could not add "${label}" to a message`, e);
                    return [];
                }
            });
            native.reply(id, "replace", JSON.stringify(entries));
        },
        copy(messageId, label) {
            const run = async () => {
                let result = copyButtons.find(button => button.label === label)?.text(messageId);
                if (typeof result === "function") result = await result();
                if (typeof result !== "string") throw new TypeError("there is no text");
                native.finishCopy(messageId, label, result);
            };
            run().catch(e => log("error")(`[Loader] "${label}" could not copy anything`, e));
        },
        translate(id, text, language) {
            const run = async () => {
                const result = await translators.at(-1)(text, language);
                if (typeof result !== "string") throw new TypeError("the translation is not a text");
                return result;
            };
            run()
                .catch(e => {
                    log("error")("[Loader] A plugin failed to translate a message", e);
                    return text;
                })
                .then(result => native.finishTranslation(id, result));
        },
        settle(id, result) {
            waiting.get(id)?.(JSON.parse(result));
            waiting.delete(id);
        },
        /** Settings are changed by editing the file, which applies right away */
        reloadSettings(text) {
            savedSettings = parse(text);
            for (const [key, spec] of Object.entries(schema)) {
                const value = savedSettings[key];
                if (!hasValue(spec) || value === undefined || value === values[key]) continue;
                if (!isValid(spec, value)) {
                    log("warn")(`[Loader] ${key} can't be set to ${JSON.stringify(value)}`);
                    continue;
                }

                values[key] = value;
                try {
                    spec.onChange?.(value);
                } catch (e) {
                    log("error")(`[Loader] Could not apply ${key}`, e);
                }
            }
        }
    };
})();
