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
    const copies = id => Object.fromEntries(mock.copyButtons.map(({ label, text }) => [label, text(id)]));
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

        async "CustomRPC shows what you filled in"() {
            const set = (key, value) => mock.set("CustomRPC", key, value);
            const wake = async () => {
                await settle();
                mock.wake();
                await settle();
                return mock.activities.CustomRPC;
            };
            // Settings can change while it is off
            const appID = "123456789012345678";
            set("appID", appID);
            equal(await wake(), undefined);

            mock.toggle("CustomRPC", true);
            equal(await wake(), { application_id: appID, type: 0 });

            for (const [key, value] of Object.entries({
                appName: "😀".repeat(200), type: "2", details: " a ", detailsURL: "https://example.com/a b", state: "Second", stateURL: "https://example.com/",
                imageBig: "logo", imageBigTooltip: "Logo", imageSmallTooltip: "No image", buttonOneText: "No link", buttonTwoText: "Site", buttonTwoURL: "https://example.com/",
                partySize: 9, partyMaxSize: 5
            })) set(key, value);
            equal(await wake(), {
                application_id: appID, type: 2, name: `${"😀".repeat(127)}…`, details: "a\u200B", state: "Second", state_url: "https://example.com/",
                assets: { large_image: "logo", large_text: "Logo" }, buttons: [{ label: "Site", url: "https://example.com/" }], party: { size: [5, 5] }
            });

            set("timestampMode", "1");
            const { timestamps } = await wake();
            equal(Math.abs(timestamps.start - Date.now() / 1000) < 5, true);

            set("state", "Third");
            mock.toggle("CustomRPC", false);
            equal(await wake(), undefined);
        },

        async "MusicRichPresence shows a track from ListenBrainz"() {
            const listen = (track_name, extra) => {
                mock.replies["https://api.listenbrainz.org/1/user/me/playing-now"] = {
                    payload: { listens: track_name ? [{ playing_now: true, track_metadata: { track_name, artist_name: "Artist", ...extra } }] : [] }
                };
            };
            const next = async () => {
                mock.wake();
                await settle();
                return mock.activities.MusicRichPresence;
            };
            mock.set("MusicRichPresence", "username", "me");
            mock.set("MusicRichPresence", "scrobblerBackend", "listenbrainz");
            mock.replies["https://musicbrainz.org/ws/2/recording/"] = {
                recordings: [{ id: "r", "artist-credit": [{ artist: { id: "a" } }], releases: [{ id: "other", title: "Other" }, { id: "l", title: "Album" }] }]
            };
            mock.replies["https://coverartarchive.org/release/l"] = { images: [{ thumbnails: { large: "http://example.com/l.jpg" } }] };

            listen('So"ng', { release_name: "Album" });
            mock.toggle("MusicRichPresence", true);
            await settle();
            const shown = {
                application_id: "1108588077900898414", type: 0, name: "some music", details: 'So"ng', details_url: "https://listenbrainz.org/track/r/",
                state: "Artist", state_url: "https://listenbrainz.org/artist/a/", status_display_type: 1,
                assets: { large_image: "https://example.com/l.jpg", large_text: "Album", large_url: "https://listenbrainz.org/release/l/", small_image: "listenbrainz-small", small_text: "ListenBrainz" }
            };
            equal(mock.activities.MusicRichPresence, shown);
            equal(mock.fetched.at(-2).endsWith(encodeURIComponent('artist:"Artist" AND recording:"So\\"ng" AND release:"Album"')), true);

            equal(/^\w+\/[\d.]+ \( https:\S+ \)$/.test(mock.userAgent), true);

            // The same track isn't looked up again
            const count = mock.fetched.length;
            mock.set("MusicRichPresence", "nameFormat", "artist-first");
            mock.set("MusicRichPresence", "shareUsername", true);
            equal(await next(), { ...shown, name: 'Artist - So"ng', buttons: [{ label: "ListenBrainz Profile", url: "https://listenbrainz.org/user/me" }] });
            equal(mock.fetched.length, count + 1);

            listen("Next", { additional_info: { recording_mbid: "r2" } });
            equal((await next()).assets, { large_image: "listenbrainz-large" });
            equal(mock.activities.MusicRichPresence.details_url, "https://listenbrainz.org/track/r2/");

            // It tries again if MusicBrainz was too busy
            const { "https://musicbrainz.org/ws/2/recording/": found, ...others } = mock.replies;
            mock.replies = others;
            listen("Busy");
            equal((await next()).details_url, undefined);
            mock.replies["https://musicbrainz.org/ws/2/recording/"] = found;
            equal((await next()).details_url, "https://listenbrainz.org/track/r/");

            listen();
            equal(await next(), undefined);

            listen("Last");
            await next();
            mock.toggle("MusicRichPresence", false);
            equal(await next(), undefined);
            mock.set("MusicRichPresence", "nameFormat", "status-name");
            mock.set("MusicRichPresence", "shareUsername", false);
        },

        async "MusicRichPresence shows a track from Last.fm and keeps the key out of the log"() {
            const url = "https://ws.audioscrobbler.com/2.0/";
            const track = { name: "S", artist: { "#text": "A/B" }, album: { "#text": "" }, url: "https://www.last.fm/music/x", image: [{ size: "large", "#text": "https://example.com/2a96cbd8b46e442fc41c2b86b821562f.png" }], "@attr": { nowplaying: "true" } };
            const problems = () => mock.logs.filter(([, text]) => text.startsWith("[MusicRichPresence]")).map(([, text]) => text);
            const next = async () => {
                mock.wake();
                await settle();
                return mock.activities.MusicRichPresence;
            };
            mock.set("MusicRichPresence", "username", "me");
            mock.set("MusicRichPresence", "scrobblerBackend", "lastfm");
            const start = problems().length;
            mock.toggle("MusicRichPresence", true);
            await settle();
            await next();
            mock.set("MusicRichPresence", "apiKey", "secret");
            mock.replies[url] = new Error(`Failed to fetch ${url}?api_key=secret`);
            equal(await next(), undefined);
            const prefix = "[MusicRichPresence] Could not find out what is playing:";
            equal(problems().slice(start), [`${prefix} Last.FM needs an API key, see the settings window`, `${prefix} Last.FM can't be reached`]);

            mock.replies[url] = { recenttracks: { track } };
            const { details, state, state_url, assets } = await next();
            equal([details, state, state_url, assets], ["S\u200B", "A/B", "https://www.last.fm/music/A%2FB", { large_image: "lastfm-large" }]);

            mock.replies[url] = { recenttracks: { track: [{ ...track, "@attr": undefined }] } };
            equal(await next(), undefined);
            mock.toggle("MusicRichPresence", false);
            mock.logs = mock.logs.filter(([, text]) => !text.startsWith("[MusicRichPresence]"));
            mock.set("MusicRichPresence", "username", "");
        },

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

        "plugins know messages that Phoenix downloads": withPlugin("ViewRaw", () => {
            const messages = [message("70", "old"), message("71", "older")];
            equal(mock.event("messagesLoaded", { messages }), { messages });
            equal(["70", "71", "72"].map(id => copies(id)["Copy Raw Content"]), ["old", "older", undefined]);
            mock.event("messageUpdate", { id: "71", channel_id: "1", content: "new" });
            equal(copies("71")["Copy Raw Content"], "new");
        }),

        "Unindent changes downloaded messages": withPlugin("Unindent", () => {
            const code = message("73", "```\n    a\n```");
            equal(mock.event("messagesLoaded", { messages: [message("74", "hi"), code] }), { messages: [message("74", "hi"), message("73", "```\na\n```")] });
            equal(code.content, "```\n    a\n```");
        }),

        "MessageLogger keeps downloaded messages": withPlugin("MessageLogger", async () => {
            const { ui } = phoenix;
            // Like the loader, which can't reach the interface yet
            Object.assign(phoenix, { ui: undefined, replaceEvent: ({ name }, payload) => ({ name, payload }) });
            try {
                const load = (...messages) => mock.event("messagesLoaded", { messages }).messages.map(({ content }) => content);
                equal(load(message("75", "first"), message("76", "hi")), ["first", "hi"]);
                // It was edited while the channel wasn't loaded, and stays that way
                equal(load(message("75", "second")), ["-# first (edited)\nsecond"]);
                equal(load(message("75", "second"), message("76", "hi")), ["-# first (edited)\nsecond", "hi"]);

                const { name, payload } = mock.event("messageDelete", { id: "76", channel_id: "1", guild_id: "9" });
                equal([name, payload.guild_id, payload.content, payload.author.id], ["messageUpdate", "9", "hi\n-# (deleted)", "5"]);
            } finally {
                Object.assign(phoenix, { ui, replaceEvent: undefined });
            }
        }),

        "Unindent is not logged as an edit": withPlugin("MessageLogger", async () => {
            await withPlugin("Unindent", () => {
                const code = message("80", "```\n    a\n```");
                mock.event("messageCreate", code);
                mock.event("messageUpdate", { ...code, embeds: [{}] });
                mock.event("messagesLoaded", { messages: [code] });
                equal(copies("80"), {});
            })();
        }),

        "MessageLinkEmbeds previews downloaded messages": withPlugin("MessageLinkEmbeds", () => {
            const [channel, linked] = ["123456789012345678", "223456789012345678"];
            const messages = [
                message("323456789012345678", `https://discord.com/channels/@me/${channel}/${linked}`, { embeds: [] }),
                message(linked, "linked", { channel_id: channel, embeds: [] })
            ];
            const loaded = mock.event("messagesLoaded", { messages }).messages;
            equal(loaded.map(({ embeds }) => embeds.map(({ description }) => description)), [["linked"], []]);
        }),

        "NoReplyMention knows who wrote downloaded messages": withPlugin("NoReplyMention", async () => {
            mock.event("messageCreate", message("78", "", { author: { id: "5", username: "a" }, member: { roles: ["8"] } }));
            mock.event("messagesLoaded", { messages: [message("77", ""), message("78", "")] });
            const pings = async id => {
                const { body } = await mock.request("POST", "/channels/1/messages", JSON.stringify({ content: "hi", message_reference: { message_id: id } }));
                return JSON.parse(body).allowed_mentions?.replied_user ?? true;
            };
            mock.set("NoReplyMention", "userList", "5");
            equal([await pings("77"), await pings("79")], [true, false]);
            mock.set("NoReplyMention", "userList", "");
            mock.set("NoReplyMention", "roleList", "8");
            equal([await pings("77"), await pings("78")], [false, true]);
            mock.set("NoReplyMention", "roleList", "");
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

        "CopyFileContents copies a text file": withPlugin("CopyFileContents", async () => {
            const url = "https://cdn.discordapp.com/attachments/1/2/file";
            const copy = (id, ...attachments) => {
                mock.event("messageCreate", message(id, "", { attachments: attachments.map(file => ({ url, size: 5, ...file })) }));
                return copies(id)["Copy File Contents"];
            };
            const image = { filename: "a.png", content_type: "image/png", url: "https://cdn.discordapp.com/image" };
            const files = [
                { filename: "a.txt", content_type: "text/plain; charset=utf-8" },
                { filename: "a", content_type: "application/json" },
                { filename: "A.RS" }
            ];
            equal(files.map((file, i) => typeof copy(`6${i}`, image, file)), ["function", "function", "function"]);
            equal([copy("65", image), copy("66", { ...files[0], size: 2 ** 20 + 1 }), copy("67")].map(text => typeof text), ["undefined", "undefined", "undefined"]);

            const before = mock.fetched.length;
            const text = copy("68", image, files[0]);
            equal(mock.fetched.length, before);
            mock.replies[url] = "hi";
            equal([await text(), mock.fetched.slice(before)], ['"hi"', [url]]);

            // The link stays out of the log
            const errorOf = () => text().then(() => "none", e => e.message);
            delete mock.replies[url];
            equal(await errorOf(), "Discord answered with status 503");
            mock.replies[url] = new Error(`error for ${url}`);
            equal(await errorOf(), "The file could not be downloaded");
            delete mock.replies[url];
        }),

        async "ShowAllMessageButtons is undone when it is turned off"() {
            await withPlugin("ShowAllMessageButtons", () => equal([...mock.tweaks], ["buttons"]))();
            equal([...mock.tweaks], []);
        },

        "ReverseImageSearch copies a link": withPlugin("ReverseImageSearch", () => {
            const url = "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&is=2";
            const search = id => copies(id)["Copy Image Search URL"];
            mock.event("messageCreate", message("50", "", { attachments: [{ url: "https://x.com/a.txt", content_type: "text/plain" }, { url, content_type: "image/png" }] }));
            mock.event("messageCreate", message("51", "", { embeds: [{ type: "rich" }, { type: "image", thumbnail: { url } }] }));
            mock.event("messageCreate", message("52", "hi", { embeds: [] }));
            const google = `https://lens.google.com/uploadbyurl?url=${encodeURIComponent(url)}`;
            equal(["50", "51", "52"].map(search), [google, google, undefined]);

            mock.set("ReverseImageSearch", "engine", "https://www.tineye.com/search?url=");
            equal(search("50"), `https://www.tineye.com/search?url=${encodeURIComponent(url)}`);
        }),

        "MessageLatency shows how late messages are": withPlugin("MessageLatency", () => {
            const DAY = 24 * 60 * 60 * 1000;
            const sent = 40n * BigInt(DAY);
            const snowflake = time => String(time << 22n);
            const show = (delay, extra) => {
                const id = snowflake(sent + BigInt(delay));
                return mock.event("messageCreate", message(id, "hi", { nonce: snowflake(sent), embeds: [], ...extra })).embeds.map(({ footer }) => footer.text);
            };
            equal([1000, 5000, 61_000, 2 * 60 * 60 * 1000 + 3000].map(delay => show(delay)), [
                [],
                ["This message was sent with a delay of 5 seconds"],
                ["This message was sent with a delay of 1 minute and 1 second"],
                ["This message was sent with a delay of 2 hours and 3 seconds"]
            ]);
            equal(show(-5000), ["This user's clock is 5 seconds ahead"]);
            equal(show(-1471228928), ["This user is probably on an old Discord app for Android"]);

            // Not a time, a bot, and no nonce
            const bot = { id: "6", username: "bot", bot: true };
            equal([show(3 * DAY), show(5000, { nonce: "abc" }), show(5000, { author: bot }), show(5000, { nonce: undefined })], [[], [], [], []]);

            // It stays when Discord adds a link preview, and other changes don't touch the embeds
            const id = snowflake(sent + 5000n);
            show(5000);
            const update = extra => mock.event("messageUpdate", { id, channel_id: "1", ...extra });
            equal(update({ embeds: [{ type: "link" }] }).embeds.map(({ type }) => type), ["link", "rich"]);
            equal(update({ content: "hi" }), { id, channel_id: "1", content: "hi" });

            mock.set("MessageLatency", "showMillis", true);
            equal(show(2500), ["This message was sent with a delay of 2 seconds and 500 milliseconds"]);
            mock.set("MessageLatency", "showMillis", false);
            const own = { author: { id: "99", username: "me" } };
            equal(show(5000, own).length, 1);
            mock.set("MessageLatency", "ignoreSelf", true);
            equal(show(5000, own), []);
            mock.set("MessageLatency", "ignoreSelf", false);
        }),

        "MessageLinkEmbeds previews messages it has seen": withPlugin("MessageLinkEmbeds", () => {
            const channel_id = "20000000000000001";
            const guild_id = "10000000000000001";
            const id = "30000000000000001";
            const link = (message, server = guild_id) => `https://discord.com/channels/${server}/${channel_id}/${message}`;
            const previews = (content, extra) => mock.event("messageCreate", message("60", content, { embeds: [], ...extra })).embeds;

            mock.event("messageCreate", message(id, "the original", { channel_id, guild_id, timestamp: "2026-12-29T12:00:00Z", author: { id: "5", username: "someone", global_name: "Some One", avatar: "abc" } }));
            const icon = "https://cdn.discordapp.com/avatars/5/abc.png?size=128";
            const preview = {
                type: "rich",
                author: { name: "Some One", icon_url: icon, proxy_icon_url: icon },
                description: `the original\n-# <#${channel_id}>`,
                timestamp: "2026-12-29T12:00:00Z"
            };
            equal(previews(`look ${link(id)} and ${link(id)}`), [preview]);
            // Not the message it says, unknown, and hidden with <>
            equal([previews(link(id).replace(channel_id, guild_id)), previews(link("30000000000000009")), previews(`<${link(id)}>`)], [[], [], []]);

            // Follows changes to both messages
            mock.event("messageUpdate", { id, channel_id, content: "changed" });
            previews(link(id));
            const update = extra => mock.event("messageUpdate", { id: "60", channel_id: "1", embeds: [{ type: "link" }], ...extra }).embeds;
            equal(update({}).map(({ description }) => description), [undefined, `changed\n-# <#${channel_id}>`]);
            equal(update(message("60", "no link anymore")), [{ type: "link" }]);

            const url = "https://cdn.discordapp.com/attachments/1/2/a.png";
            mock.event("messageCreate", message("30000000000000002", "", { channel_id, attachments: [{ url, content_type: "image/png", width: 5, height: 6 }] }));
            equal(previews(link("30000000000000002", "@me")), [{ type: "rich", author: { name: "someone" }, description: "[no content, 1 attachment]", image: { url, width: 5, height: 6 } }]);

            mock.set("MessageLinkEmbeds", "listMode", "whitelist");
            equal(previews(link(id)), []);
            mock.set("MessageLinkEmbeds", "idList", `7, ${guild_id}`);
            equal(previews(link(id)).length, 1);
            mock.set("MessageLinkEmbeds", "listMode", "blacklist");
            equal(previews(link(id)), []);
            mock.set("MessageLinkEmbeds", "idList", "");

            mock.event("messageDelete", { id, channel_id });
            equal(previews(link(id)), []);
        }),

        "added embeds are not logged as an edit": withPlugin("MessageLogger", async () => {
            await withPlugin("MessageLatency", () => {
                const received = message("167772160000", "hi", { nonce: "10000000000000000", embeds: [] });
                mock.event("messageCreate", received);
                mock.event("messageUpdate", { ...received, nonce: undefined, embeds: [{ type: "link" }] });
                equal(copies("167772160000"), {});
            })();
        }),

        "OnePingPerDM silences until you read": withPlugin("OnePingPerDM", async () => {
            const SILENT = 1 << 12;
            let last = 10000000000000000n;
            const receive = extra => mock.event("messageCreate", message(String(++last), "hi", { channel_type: 1, ...extra }));
            const isSilent = extra => ((receive(extra).flags ?? 0) & SILENT) !== 0;

            equal([isSilent(), isSilent(), isSilent({ channel_id: "2" }), isSilent({ channel_id: "2" })], [false, true, false, true]);
            equal(receive({ flags: 4 }).flags, 4 | SILENT);
            equal([isSilent({ guild_id: "3", channel_id: "3" }), isSilent({ guild_id: "3", channel_id: "3" })], [false, false]);

            // Reading an older message is not enough
            const ack = id => mock.request("POST", `/channels/1/messages/${id}/ack`, "{}");
            equal([isSilent(), isSilent()], [true, true]);
            await ack(last - 1n);
            equal(isSilent(), true);
            await ack(last);
            equal([isSilent(), isSilent()], [false, true]);
            await mock.request("POST", "/read-states/ack-bulk", `{"read_states":[{"channel_id":"1","message_id":${last}}]}`);
            equal([isSilent(), isSilent()], [false, true]);
            mock.event("messageAck", { channel_id: "1", message_id: String(last) });
            equal([isSilent(), isSilent()], [false, true]);
            // Your own message means that you have read the others
            equal([isSilent({ author: { id: "99", username: "me" } }), isSilent(), isSilent()], [false, false, true]);

            const mentions = [{ id: "99" }];
            equal([isSilent({ mentions }), isSilent({ mention_everyone: true })], [true, true]);
            mock.set("OnePingPerDM", "allowMentions", true);
            mock.set("OnePingPerDM", "allowEveryone", true);
            equal([isSilent({ mentions }), isSilent({ mention_everyone: true }), isSilent({ mentions: [{ id: "5" }] })], [false, false, true]);
            mock.set("OnePingPerDM", "allowMentions", false);
            mock.set("OnePingPerDM", "allowEveryone", false);

            mock.set("OnePingPerDM", "channelToAffect", "group_dm");
            equal([isSilent(), isSilent({ channel_type: 3 })], [false, true]);
            mock.set("OnePingPerDM", "channelToAffect", "both_dms");
        }),

        async "every plugin cleans up after itself"() {
            const plugins = Object.keys(mock.schema).filter(key => !key.includes("_"));
            for (const plugin of plugins) mock.toggle(plugin, true);
            await settle();
            equal([...mock.tweaks].sort(), ["buttons", "dmCall", "folders", "friendRequests", "guildAfk", "messageRequests"]);

            mock.unload.forEach(cleanup => cleanup());
            equal([mock.tweaks.size, mock.commands.size, mock.actions.length, mock.accessories.length, mock.buttons.length, mock.copyButtons.length], [0, 0, 0, 0, 0, 0]);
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
