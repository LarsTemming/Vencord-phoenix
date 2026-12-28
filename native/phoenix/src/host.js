/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// The `phoenix` object that src/phoenix is written against, see src/phoenix/runtime.ts. `gateway` is empty and `ui` and
// `commands` are missing, because the loader has no hooks for those parts of Phoenix yet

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
    for (const key of ["__native", "__settings", "__storage"]) delete globalThis[key];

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
        const original = match && body && JSON.parse(body).content;
        if (typeof original !== "string" || !original) return body;

        let text = original;
        for (const hook of [...sendHooks]) {
            const result = hook(text, { channelId: match[1], currentUserId: null });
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

    let schema = {};
    const values = {};
    const hasValue = spec => "default" in spec || spec.type === "switch";
    const saveSettings = () => native.saveSettings(JSON.stringify({ ...savedSettings, ...values }, null, 4));

    globalThis.phoenix = {
        platform: "windows",
        gateway: {},
        hook() { },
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
