/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// A stand-in for what native/phoenix provides, plus the parts of Phoenix it can't reach yet. Runs inside the test context

const mock = {
    values: {}, schema: {}, storage: {}, logs: [], hooks: {}, sendHooks: [], requestHooks: [], commands: new Map(),
    actions: [], accessories: [], buttons: [], copyButtons: [], translators: [], local: [], requests: [], toasts: [], enqueued: [], fetched: [],
    tweaks: new Set(), unload: [], activities: {}, sleeping: [], replies: {}, restartRequested: false,

    toggle(plugin, enabled) {
        mock.values[plugin] = enabled;
        mock.schema[plugin].onChange(enabled);
    },
    set(plugin, key, value) {
        mock.values[`${plugin}_${key}`] = value;
        mock.schema[`${plugin}_${key}`].onChange(value);
    },
    send(text, channelId = "1") {
        for (const hook of mock.sendHooks) {
            const result = hook(text, { channelId });
            if (result === false) return false;
            if (typeof result === "string") text = result;
        }
        return text;
    },
    async request(method, path, body = "") {
        const matching = mock.requestHooks.filter(({ filter: f }) =>
            (!f.method || f.method === method)
            && (!f.pathPrefix || path.startsWith(f.pathPrefix))
            && (!f.pathSuffix || path.endsWith(f.pathSuffix))
            && (!f.pathIncludes || path.includes(f.pathIncludes))
        );
        for (const { handler } of matching) {
            const result = await handler({ method, path, body });
            if (result === false || result?.response) return result;
            if (result?.body !== undefined) body = result.body;
        }
        return { body };
    },
    event(name, payload) {
        for (const { before } of mock.hooks[name] ?? []) {
            const result = before?.(payload);
            if (result === false) return false;
            if (result) payload = result;
        }
        for (const { after } of mock.hooks[name] ?? []) after?.(payload, true);
        return payload;
    },
    /** Ends every `sleep` */
    wake() {
        for (const wake of mock.sleeping.splice(0)) wake();
    },
    run: (name, options, subcommand) => mock.commands.get(name).execute("", { channelId: "1", options, subcommand })
};

const runtime = (() => {
    const add = (list, item) => {
        list.push(item);
        const remove = () => { list.splice(list.indexOf(item), 1); };
        remove.update = patch => { if (patch && typeof patch === "object") Object.assign(item, patch); };
        return remove;
    };
    const tweak = name => {
        mock.tweaks.add(name);
        return () => mock.tweaks.delete(name);
    };
    const log = level => (...args) => mock.logs.push([level, args.join(" ")]);
    const response = (status, body) => ({ status, ok: status < 300, text: () => JSON.stringify(body), json: () => body });

    return {
        platform: "windows",
        gateway: Object.fromEntries(["messageCreate", "messageUpdate", "messageDelete", "messageDeleteBulk", "messageAck", "messagesLoaded"].map(name => [name, { name }])),
        hook: ({ name }, hooks) => { (mock.hooks[name] ??= []).push(hooks); },
        enqueue: ({ name }, payload) => { mock.enqueued.push([name, payload]); },
        here: () => ({ channelId: "1", guildId: null, userId: "99" }),
        onUnload: cleanup => { mock.unload.push(cleanup); },
        sleep: () => new Promise(resolve => { mock.sleeping.push(resolve); }),
        setActivity(plugin, activity) {
            // Without the parts that are undefined, like the loader sends it
            if (activity) mock.activities[plugin] = JSON.parse(JSON.stringify(activity));
            else delete mock.activities[plugin];
        },
        async fetch(url, { headers } = {}) {
            mock.fetched.push(url);
            mock.userAgent = headers?.["User-Agent"];
            const reply = mock.replies[url.split("?", 1)[0]];
            if (reply instanceof Error) throw reply;
            return response(reply ? 200 : 503, reply);
        },
        log: { debug: log("debug"), info: log("info"), warn: log("warn"), error: log("error") },
        storage: {
            get: key => mock.storage[key] && JSON.parse(mock.storage[key]),
            set: (key, value) => { mock.storage[key] = JSON.stringify(value); }
        },
        settings: {
            define(schema) {
                if (Object.keys(mock.schema).length) throw new Error("settings were defined twice");
                mock.schema = schema;
                for (const [key, spec] of Object.entries(schema)) mock.values[key] = spec.default;
                return mock.values;
            },
            requestRestart: () => { mock.restartRequested = true; }
        },
        messages: {
            addLocal: (channelId, content) => { mock.local.push(content); return "local"; },
            onSend: hook => add(mock.sendHooks, hook)
        },
        discord: {
            onRequest: (filter, handler) => add(mock.requestHooks, { filter, handler }),
            async request(path, { method = "GET", body } = {}) {
                mock.requests.push({ method, path, body });
                return response(200, mock.replies[`${method} ${path}`] ?? {});
            }
        },
        commands: {
            register(command) {
                const names = [command, ...command.options ?? [], ...command.subcommands ?? []].map(c => c.name);
                for (const name of names) {
                    if (!/^[^\sA-Z]{1,32}$/.test(name)) throw new Error(`invalid command or option name: ${name}`);
                }
                mock.commands.set(command.name, command);
                return () => mock.commands.delete(command.name);
            },
            list: () => [...mock.commands.values()]
        },
        disableCallIdle: tweak,
        hideCount: tweak,
        plainFolderIcons: () => tweak("folders"),
        showAllMessageButtons: () => tweak("buttons"),
        translateMessages: translate => add(mock.translators, translate),
        messageButtons: { addCopy: options => add(mock.copyButtons, options) },
        ui: {
            addComposerButton: button => add(mock.buttons, button),
            addMessageAccessory: accessory => add(mock.accessories, accessory),
            addMessageAction: action => add(mock.actions, action),
            toast: text => { mock.toasts.push(text); }
        }
    };
})();

// Not plain assignments, so that TypeScript doesn't mistake these for the types of the real globals
Object.assign(globalThis, { mock, phoenix: runtime });
