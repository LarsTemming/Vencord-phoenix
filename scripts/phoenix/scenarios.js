/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// Runs inside the test context, after the mock runtime and the bundle

const scenarios = (() => {
    const equal = (actual, expected) => {
        const [a, b] = [actual, expected].map(v => JSON.stringify(v));
        if (a !== b) throw new Error(`expected ${b}, got ${a}`);
    };
    const settle = async () => { for (let i = 0; i < 20; i++) await null; };
    const withPlugin = (name, run) => async () => {
        mock.toggle(name, true);
        await settle();
        try {
            await run();
        } finally {
            mock.toggle(name, false);
        }
    };
    const copies = id => Object.fromEntries(mock.messageCopies.map(({ label, text }) => [label, text(id)]));
    const action = label => mock.actions.find(a => a.label === label);
    const message = (id, content, extra) => ({ id, channel_id: "1", content, author: { id: "5", username: "someone" }, ...extra });
    const event = (type, properties) => ({ type, properties });

    return {
        "only required plugins start by default"() {
            equal(mock.logs.filter(([level]) => level !== "info"), []);
            equal(mock.schema.NoTrack, undefined);
            equal(mock.schema.ClearURLs.default, false);
            equal(mock.requestHooks.length, 3);
        },

        async "NoTrack blocks analytics but keeps badge events"() {
            equal(await mock.request("POST", "/metrics/v2", "{}"), { response: { status: 204 } });
            equal(await mock.request("POST", "/science", JSON.stringify({ events: [event("app_opened")] })), { response: { status: 204 } });

            const { body } = await mock.request("POST", "/science", JSON.stringify({ events: [event("app_opened"), event("launch_game")] }));
            equal(JSON.parse(body).events, [event("launch_game")]);

            mock.set("NoTrack", "disableAnalytics", false);
            equal(await mock.request("POST", "/metrics/v2", "{}"), { body: "{}" });
            mock.set("NoTrack", "disableAnalytics", true);
        },

        "ClearURLs cleans sent and edited messages": withPlugin("ClearURLs", async () => {
            equal(mock.send("see https://example.com/a?utm_source=x&id=a%20b#top ok"), "see https://example.com/a?id=a%20b#top ok");
            equal(mock.send("https://example.com/?utm_source=x"), "https://example.com/");
            equal(mock.send("no links"), "no links");

            const { body } = await mock.request("PATCH", "/channels/1/messages/2", '{"content":"https://example.com/?utm_source=x","nonce":1234567890123456789}');
            equal(body, '{"content":"https://example.com/","nonce":1234567890123456789}');
        }),

        "Unindent trims code blocks": withPlugin("Unindent", () => {
            equal(mock.send("```js\n    a\n      b\n```"), "```js\na\n  b\n```");

            const received = message("40", "look:\n```js\n\ta\n\t\tb\n```");
            equal(mock.event("messageCreate", received), { ...received, content: "look:\n```js\na\n    b\n```" });
            equal(received.content, "look:\n```js\n\ta\n\t\tb\n```");
            equal(mock.event("messageUpdate", { id: "40", embeds: [] }), { id: "40", embeds: [] });
        }),

        "disabled plugins leave messages alone"() {
            equal(mock.send("https://example.com/?utm_source=x"), "https://example.com/?utm_source=x");
        },

        "FriendInvites manages invites": withPlugin("FriendInvites", async () => {
            mock.replies["POST /users/@me/invites"] = { code: "abc", expires_at: "2026-12-28T00:00:00Z", max_uses: 5 };
            mock.run("create-friend-invite");
            await settle();
            if (!mock.local.at(-1).startsWith("discord.gg/abc")) throw new Error(`unexpected reply: ${mock.local.at(-1)}`);

            mock.run("revoke-friend-invites");
            await settle();
            equal(mock.requests.at(-1), { method: "DELETE", path: "/users/@me/invites" });
        }),

        "SilentTyping blocks typing": withPlugin("SilentTyping", async () => {
            equal(await mock.request("POST", "/channels/1/typing"), { response: { status: 204 } });

            mock.set("SilentTyping", "showTypingIn", "1, 2");
            equal(await mock.request("POST", "/channels/1/typing"), { body: "" });
            equal(await mock.request("POST", "/channels/3/typing"), { response: { status: 204 } });

            mock.run("silenttype", {});
            equal(await mock.request("POST", "/channels/3/typing"), { body: "" });
            mock.run("silenttype", { value: true });
            equal(await mock.request("POST", "/channels/3/typing"), { response: { status: 204 } });
        }),

        "SilentMessageToggle silences one message": withPlugin("SilentMessageToggle", async () => {
            const send = async channel => (await mock.request("POST", `/channels/${channel}/messages`, '{"content":"1234567890123456789","nonce":1234567890123456789}')).body;
            const plain = '{"content":"1234567890123456789","nonce":1234567890123456789}';

            equal(await send(1), plain);
            mock.buttons[0].onPress({ channelId: "1" });
            equal(await send(1), '{"content":"1234567890123456789","nonce":1234567890123456789,"flags":4096}');
            equal(await send(1), plain);

            mock.buttons[0].onPress({ channelId: "1" });
            equal(await send(2), plain);
            equal(await send(1), plain);
        }),

        "Translate asks Google and shows problems in the message": withPlugin("Translate", async () => {
            const service = "https://translate-pa.googleapis.com/v1/translate";
            const [translate] = mock.translators;
            mock.replies[service] = { translation: "hallo & dag", sourceLanguage: "en" };
            equal(await translate("hi & bye?\n#1", "en-US"), "hallo & dag");
            equal(mock.fetched.at(-1).endsWith("&query.sourceLanguage=auto&query.targetLanguage=en-US&query.text=hi%20%26%20bye%3F%0A%231"), true);

            mock.set("Translate", "receivedOutput", "nl");
            await translate("hi", "en-US");
            equal(mock.fetched.at(-1).includes("&query.targetLanguage=nl&"), true);
            mock.set("Translate", "receivedOutput", "");

            const note = reason => `secret\n-# Could not translate this: ${reason}. Revert the translation to try again.`;
            for (const [reply, reason] of [
                [undefined, "Google Translate answered with status 503"],
                [{}, "Google Translate didn't answer with a translation"],
                [new Error("Failed to fetch https://example.com/?text=secret"), "Google Translate can't be reached"]
            ]) {
                mock.replies[service] = reply;
                equal(await translate("secret", "nl"), note(reason));
            }
            const logs = mock.logs.splice(0).map(([, text]) => text).join();
            equal([logs.includes("Could not translate"), logs.includes("secret")], [true, false]);

            mock.toggle("Translate", false);
            equal(mock.translators.length, 0);
        }),

        "NoReplyMention only changes replies": withPlugin("NoReplyMention", async () => {
            const send = async body => JSON.parse((await mock.request("POST", "/channels/1/messages", JSON.stringify(body))).body);

            equal((await send({ content: "a", message_reference: { message_id: "2" } })).allowed_mentions.replied_user, false);
            equal(await send({ content: "a" }), { content: "a" });
            equal(await send({ message_reference: { type: 1 } }), { message_reference: { type: 1 } });
        }),

        "NoReplyMention follows its lists": withPlugin("NoReplyMention", async () => {
            const reply = async id => (await mock.request("POST", "/channels/1/messages", `{"content":"a","message_reference":{"message_id":${id}}}`)).body;
            const mayPing = async id => {
                const body = await reply(id);
                if (!body.includes(id)) throw new Error(`the id changed: ${body}`);
                return JSON.parse(body).allowed_mentions === undefined;
            };
            const all = async () => [await mayPing('"30"'), await mayPing("1234567890123456789"), await mayPing('"32"'), await mayPing('"33"')];

            mock.event("messageCreate", message("30", "", { author: { id: "7", username: "listed" } }));
            mock.event("messageCreate", message("1234567890123456789", "", { member: { roles: ["8", "9"] } }));
            mock.event("messageCreate", message("32", "", { member: { roles: ["8"] } }));
            equal(await all(), [false, false, false, false]);

            mock.set("NoReplyMention", "userList", "6, 7");
            mock.set("NoReplyMention", "roleList", "9");
            equal(await all(), [true, true, false, false]);

            mock.set("NoReplyMention", "shouldPingListed", "false");
            equal(await all(), [false, false, true, true]);
            mock.set("NoReplyMention", "shouldPingListed", "true");
        }),

        "AnonymiseFileNames renames new files": withPlugin("AnonymiseFileNames", async () => {
            const send = async (method, path, body) => JSON.parse((await mock.request(method, path, JSON.stringify(body))).body);
            const upload = async name => (await send("POST", "/channels/1/attachments", { files: [{ filename: name, file_size: 5, id: "0" }] })).files[0];
            const check = (name, pattern) => { if (!pattern.test(name)) throw new Error(`unexpected name: ${name}`); };

            const file = await upload("me at home.png");
            check(file.filename, /^[0-9a-z]{7}\.png$/);
            equal([file.file_size, file.id], [5, "0"]);
            check((await upload("a.b.tar.gz")).filename, /^[0-9a-z]{7}\.tar\.gz$/);
            check((await upload("README")).filename, /^[0-9a-z]{7}$/);
            check((await upload("SPOILER_a.png")).filename, /^SPOILER_[0-9a-z]{7}\.png$/);

            mock.set("AnonymiseFileNames", "method", "1");
            const uploaded = { id: "0", filename: "me.png", uploaded_filename: "x/abc.png" };
            const voice = { ...uploaded, filename: "voice-message.ogg", waveform: "AA==" };
            const kept = { id: "5", filename: "old.png" };
            const renamed = { ...uploaded, filename: "image.png" };
            equal(await send("POST", "/channels/1/messages", { content: "a", attachments: [uploaded, voice] }), { content: "a", attachments: [renamed, voice] });
            equal(await send("PATCH", "/channels/1/messages/2", { attachments: [kept, uploaded] }), { attachments: [kept, renamed] });
            equal(await send("POST", "/channels/1/threads", { name: "a", message: { attachments: [uploaded] } }), { name: "a", message: { attachments: [renamed] } });

            mock.set("AnonymiseFileNames", "method", "2");
            check((await upload("me.png")).filename, /^\d{13}\.png$/);
            mock.set("AnonymiseFileNames", "method", "0");
        }),

        "TextReplace applies its rules": withPlugin("TextReplace", () => {
            mock.set("TextReplace", "rules", "brb => be right back\n/(\\d+)eur/gi => €$1\n/(/ => x\nnot a rule");
            equal(mock.send("brb 5EUR"), "be right back €5");
        }),

        "SendTimestamps converts times": withPlugin("SendTimestamps", () => {
            const hours = text => {
                const [, seconds] = /^<t:(\d+):t>$/.exec(mock.send(text));
                if (seconds * 1000 < Date.now() - 1000) throw new Error(`${text} is in the past`);
                return new Date(seconds * 1000).getHours();
            };
            equal(["`17:59`", "`12:00 AM`", "`12:30PM`", "`1:15 pm`", "`24:00`"].map(hours), [17, 0, 12, 13, 0]);
            equal(mock.send("`25:00` `10:75`"), "`25:00` `10:75`");
        }),

        "MessageLogger keeps deleted and edited messages": withPlugin("MessageLogger", () => {
            const render = id => mock.accessories[0].render({ messageId: id });

            mock.event("messageCreate", message("10", "first"));
            mock.event("messageUpdate", message("10", "second"));
            mock.event("messageUpdate", message("10", "second", { embeds: [{}] }));
            equal(render("10").text, "first (edited)");
            equal([copies("10"), copies("11")], [{ "Copy Edit History": "first\n\nsecond" }, {}]);
            equal(mock.event("messageDelete", { id: "10", channel_id: "1" }), false);
            equal(render("10").text, "first (edited)\n(deleted)");

            const bot = message("11", "beep", { author: { id: "6", username: "bot", bot: true } });
            mock.event("messageCreate", bot);
            equal(mock.event("messageDelete", { id: "11", channel_id: "1" }), { id: "11", channel_id: "1" });

            mock.accessories[0].render({ messageId: "12", message: message("12", "from history") });
            equal(mock.event("messageDeleteBulk", { ids: ["11", "12"], channel_id: "1" }), { ids: ["11"], channel_id: "1" });
            equal(mock.event("messageDeleteBulk", { ids: ["12"], channel_id: "1" }), false);

            const remove = action("Remove Deleted Message");
            equal(remove.visible({ messageId: "10" }), true);
            remove.onPress({ messageId: "10", channelId: "1" });
            equal(mock.enqueued.at(-1), ["messageDelete", { id: "10", channel_id: "1" }]);
            equal(remove.visible({ messageId: "10" }), false);
        }),

        "MessageLogger lets deletes through when disabled"() {
            equal(mock.event("messageDelete", { id: "12", channel_id: "1" }), { id: "12", channel_id: "1" });
        },

        "UnsuppressEmbeds flips only its own flag": withPlugin("UnsuppressEmbeds", async () => {
            const ctx = { messageId: "2", channelId: "1", message: message("2", "", { flags: 4 | 16, embeds: [] }) };
            equal([action("Unsuppress Embeds").visible(ctx), action("Suppress Embeds").visible(ctx)], [true, false]);
            action("Unsuppress Embeds").onPress(ctx);
            await settle();
            equal(mock.requests.at(-1), { method: "PATCH", path: "/channels/1/messages/2", body: { flags: 16 } });
        }),

        "ViewRaw copies messages it has seen": withPlugin("ViewRaw", () => {
            const seen = message("20", "**raw**", { embeds: [] });
            mock.event("messageCreate", seen);
            equal(copies("20"), { "Copy Raw Content": "**raw**", "Copy Message JSON": JSON.stringify(seen, null, 4) });
            equal(copies("21"), {});

            mock.event("messageUpdate", { id: "20", channel_id: "1", content: "new" });
            equal(copies("20")["Copy Message JSON"], JSON.stringify({ ...seen, content: "new" }, null, 4));

            // It forgets them once no plugin needs them anymore
            mock.toggle("ViewIcons", true);
            mock.toggle("ViewRaw", false);
            mock.toggle("ViewRaw", true);
            equal(copies("20")["Copy Raw Content"], "new");
            mock.toggle("ViewIcons", false);
            mock.toggle("ViewRaw", false);
            mock.toggle("ViewRaw", true);
            equal(copies("20"), {});
        }),

        "CustomCommands replaces what you send": withPlugin("CustomCommands", () => {
            mock.set("CustomCommands", "tags", "Greet => Hi {{who}}, {{text=welcome}}!\\nBye {{who}}\nbrb => Be right back\nbroken\nlate => {{why=busy}}, {{who}}");
            const results = {
                "!greet you": "Hi you, welcome!\nBye you",
                '!GREET "you two" good {{who}} morning': "Hi you two, good {{who}} morning!\nBye you two",
                "!late me too much work": "too much work, me",
                "!brb": "Be right back",
                // Not commands
                "!brb soon": "!brb soon",
                "!greet": "!greet",
                "!other": "!other",
                "! brb": "! brb",
                "brb": "brb",
                "!broken": "!broken"
            };
            equal(Object.keys(results).map(text => mock.send(text)), Object.values(results));

            mock.set("CustomCommands", "prefix", "/");
            equal([mock.send("/brb"), mock.send("!brb")], ["Be right back", "!brb"]);
        }),

        "CopyUserURLs copies a link": withPlugin("CopyUserURLs", () => {
            mock.event("messageCreate", message("22", ""));
            mock.event("messageCreate", message("23", "", { webhook_id: "5" }));
            equal([copies("22"), copies("23")], [{ "Copy User URL": "<https://discord.com/users/5>" }, {}]);
        }),

        "ViewIcons copies a link": withPlugin("ViewIcons", () => {
            const by = (id, avatar) => mock.event("messageCreate", message(id, "", { author: { id: "5", username: "someone", avatar } }));
            by("24", "abc");
            by("25", "a_abc");
            by("26", null);
            const link = file => `https://cdn.discordapp.com/avatars/5/${file}?size=4096`;
            equal(["24", "25", "26"].map(id => copies(id)["Copy Avatar URL"]), [link("abc.png"), link("a_abc.gif"), undefined]);
        }),

        "CopyEmojiMarkdown copies each emoji once": withPlugin("CopyEmojiMarkdown", () => {
            mock.event("messageCreate", message("27", "hi <:a:1> <a:b_2:2><:a:1> :smile:"));
            mock.event("messageCreate", message("28", "hi :smile:"));
            equal([copies("27"), copies("28")], [{ "Copy Emoji Markdown": "<:a:1> <a:b_2:2>" }, {}]);
        }),

        "VoiceDownload copies a link": withPlugin("VoiceDownload", () => {
            const attachments = [{ url: "https://cdn.discordapp.com/attachments/1/2/voice-message.ogg" }];
            mock.event("messageCreate", message("29", "", { flags: 1 << 13, attachments }));
            mock.event("messageCreate", message("30", "", { flags: 0, attachments }));
            equal([copies("29"), copies("30")], [{ "Copy Voice Message URL": attachments[0].url }, {}]);
        }),

        async "every plugin cleans up after itself"() {
            const plugins = Object.keys(mock.schema).filter(key => !key.includes("_"));
            for (const plugin of plugins) mock.toggle(plugin, true);
            await settle();
            equal([...mock.tweaks].sort(), ["dmCall", "folders", "friendRequests", "guildAfk", "messageRequests"]);

            mock.unload.forEach(cleanup => cleanup());
            equal([mock.tweaks.size, mock.commands.size, mock.actions.length, mock.accessories.length, mock.buttons.length, mock.messageCopies.length], [0, 0, 0, 0, 0, 0]);
        },

        "only the invalid rule logged an error"() {
            equal(mock.logs.filter(([level]) => level === "error" || level === "warn"), [["error", "[TextReplace] Invalid rule: /(/ => x"]]);
        }
    };
})();

mock.replies["https://raw.githubusercontent.com/ClearURLs/Rules/master/data.min.json"] = {
    providers: { globalRules: { urlPattern: ".*", rules: ["utm_source"] } }
};

globalThis.runScenarios = async () => {
    const failures = [];
    for (const [name, run] of Object.entries(scenarios)) {
        try {
            await run();
        } catch (e) {
            failures.push(`${name}: ${e.message}`);
        }
    }
    return JSON.stringify({ total: Object.keys(scenarios).length, failures });
};
