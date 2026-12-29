# Vencord for Discord Phoenix

This is unofficial, and not made or supported by the Vencord team or Discord.

Phoenix is Discord's native client. It is a compiled Rust app without Electron, webpack or React, so the regular Vencord build can't be injected into it. This folder has a separate build for it, and [native/phoenix](../../native/phoenix) has the loader that runs it inside Phoenix.

Client mods are against Discord's Terms of Service. Phoenix checks itself for code that isn't Discord's, and Vencord does not hide from that. Antivirus programs can also flag the loader, because it loads code into another program.

## Build and run

This needs Windows, pnpm 12 (or `npx pnpm@12.29.0` in place of `pnpm`), and [Rust](https://rustup.rs) with the Visual Studio C++ build tools.

```sh
pnpm install
pnpm buildPhoenix
pnpm buildPhoenixLoader
```

This makes two programs in `dist/phoenix`:

- `vencord-phoenix-settings.exe` opens the settings window. Its switch "Load Vencord when Discord starts" adds it to Windows' startup apps as `vencord-phoenix-settings.exe --background`, which has an icon next to the clock and loads Vencord into every version of Phoenix that starts.
- `vencord-phoenix.exe` starts Discord if needed and loads Vencord into it once. `--channel canary` or `--channel ptb` picks another version of Discord.

None of Discord's files are changed.

If Discord crashes, or you close it while it doesn't respond, Vencord pauses: Discord starts without it until you choose **Load Vencord again** in the settings window. This only works while the background program runs. `vencord-problem.log` keeps the log from before the problem.

## Settings

Plugins and options that are switches are in Discord's own settings, on the page **Plugins** under **Vencord**. The settings window has all options.

Every plugin there has its own card with what it does, and the search box at the top finds plugins by name, description or option. To see more about how to use them, turn on **Explain what each plugin does** at the top of that page, or open **What does this do?** below a plugin in the settings window.

Both edit `%LOCALAPPDATA%\VencordPhoenix\settings.json`. You can also edit that file yourself. Changes apply when it is saved. `vencord.log` in the same folder shows what Vencord is doing.

Like in regular Vencord, everything except NoTrack is off by default.

## Plugins

These work:

| Plugin | Differences from regular Vencord |
| --- | --- |
| AnonymiseFileNames | Renames every file you send while it is on. No button on single files |
| ClearURLs | None, this runs the same source file |
| CustomCommands | You send `!name` as a message instead of picking a slash command, and write the commands in the settings window, one `name => message` per line. Text after the name fills in the arguments |
| CustomRPC | One activity instead of several profiles, without a preview. It needs an application ID, can't be a stream, and has no times of your own choice |
| DisableCallIdle | None. After turning it off, it can still apply to the call you are in |
| MessageLatency | A note below the message instead of an icon next to the name. Only messages that arrive while the plugin is on |
| MessageLinkEmbeds | Only previews messages that Phoenix has loaded while the plugin was on, and never asks Discord for others. Always the same kind of preview, with one image |
| MessageLogger | Shows deleted messages and old versions of edited ones as small text in the message itself. See below |
| MusicRichPresence | Last.fm only works with an API key, and there are no other ListenBrainz servers. It can't hide when you have another activity or Spotify is open |
| NoPendingCount | No option for Nitro offers. Counts change the next time Discord draws them |
| NoReplyMention | Also disables pings that you turned on for a reply. The lists only work for replies to messages that Phoenix has loaded while Vencord was running, and the one with roles only to new ones. Holding shift does nothing |
| NoTrack | Blocks analytics and metrics requests. Does not block crash reports |
| OnePingPerDM | Turns the repeated messages into silent ones, so they also have the icon for that. The very first time, it starts once you have sent a message, because the loader doesn't know who you are before that |
| PlainFolderIcon | None. Closed folders look like open ones |
| SendTimestamps | Only the text shortcut, no date picker |
| ShowAllMessageButtons | Doesn't show **Delete**, because with shift Discord doesn't ask if you are sure. That still needs shift |
| SilentMessageToggle | No chat bar button. Every message you send is silent while the plugin is on |
| SilentTyping | No chat bar button and no command |
| TextReplace | Rules are written as text, one `find => replace` per line |
| Translate | Only messages you receive or sent, not what you are typing. Uses Google Translate, without DeepL or Kagi, and always detects the language. The translation replaces the message until you click on **Revert Translation**, which the button **Translate** turns into. Discord's notice names its own language, also if you picked another one |
| Unindent | Messages that were already loaded when you turn it on keep their indentation |

These add a button that copies something to the bar you get by hovering over a message, before Discord's **More**:

| Plugin | Differences from regular Vencord |
| --- | --- |
| CopyEmojiMarkdown | Copies all custom emojis in a message. Not in the emoji picker |
| CopyFileContents | Only the first text file of a message, up to 1 MB. It is downloaded from Discord when you click the button |
| CopyUserURLs | Copies the link of a message's author. Not in the menu of users |
| ReverseImageSearch | Copies a link to search for the first image in a message, with the search engine from the settings window |
| ViewIcons | Copies a link to the avatar of a message's author. No server icons or banners |
| ViewRaw | Copies the raw content or the JSON of a message, but doesn't show it |
| VoiceDownload | Copies a link to a voice message, to download it in your browser |

They only know messages that Phoenix has loaded while the plugin was on, up to 2000. Other messages don't get these buttons. They aren't there while you hold shift either, because Discord then shows more of its own. With ShowAllMessageButtons on, they always are.

MessageLogger works by turning deletes into edits before Phoenix sees them, so it has some limits:

- It only knows messages that Phoenix has loaded while the plugin was on, up to 5000. Others are deleted as usual.
- Deleted messages are gone once Phoenix loads the channel from Discord again. Edited ones keep their old text.
- Messages that are deleted in bulk, for example by a moderation bot, are not kept.
- Your own messages don't show their edit history. The button **Copy Edit History** has it when you hover over them.

These are ported, but stay off until the loader can reach more of Phoenix:

- Slash commands: FriendInvites
- Its interface: UnsuppressEmbeds

## How the loader works

- The background program or `vencord-phoenix.exe` uses a [window hook](https://learn.microsoft.com/windows/win32/winmsg/hooks) to load `vencord_core.dll` into Phoenix.
- The library runs `vencord.js` in QuickJS. `host.js` provides the `phoenix` object that the plugins use.
- Searching a version of Discord takes a few seconds, and plugins miss what happens in that time. The loader keeps what it found in `found.json`, next to the settings, so this only happens after an update of Discord or Vencord. That file is deleted if Discord crashes or freezes.
- Phoenix sends its requests with the open source library reqwest. The loader finds its `execute_request` function by an error message inside it, and hooks that. If the function looks different than expected, Vencord stays off.
- Events from Discord go through one function that decompresses them. The loader finds it by the name of its source file, and hooks it to change events that a plugin asked for. If it can't find that function, the plugins that change messages you get and those that copy something of a message stop working, and NoReplyMention and Unindent only change what you send.
- Older messages are downloaded by Phoenix. One function reads all answers of Discord's API, and the loader finds it by its source file and how it returns an answer. It only looks at answers that are a list of messages. Without it, plugins only know messages that arrive while they are on.
- The bar for a message is made by one function per button. The loader finds the one for "More" by its name, and adds Vencord's buttons before it with the function that makes all of them. A click is a message with the number of the button, and the loader handles those with a number that Discord doesn't use. If anything is different, only the plugins that need it are missing. Another function decides which of Discord's own buttons there are. With ShowAllMessageButtons on, the loader tells it that you hold shift.
- Leaving a call after a while is done by tasks that wait first. The loader finds them by what they log, and keeps them waiting.
- The counts of friend and message requests come from three small functions, which the loader finds by the buttons that use them. It passes 0 to them, like when there are no requests.
- Folders get a plain icon by changing one jump in memory, which normally depends on whether a folder is open. The loader only changes it if it is exactly as expected, and restores it when you turn the plugin off.
- Notes and previews below messages are embeds that the loader adds to a message before Phoenix sees it. Phoenix draws them like those of bots.
- Phoenix can translate messages itself, but only for Discord's staff, with a server of Discord. While Translate is on, a button in that bar starts the same translation, and the loader gives Phoenix the text from Google in place of that request. Discord's server is never asked, and other things for staff stay hidden.
- Activities on your profile use the local connection that Discord has for games. Each version of Discord has its own, so the loader uses the first one that belongs to the program it is in. Others only see them if you share your activity in Discord's settings.
- The settings window lists what is in `plugins.json`, which `pnpm buildPhoenix` makes by running `vencord.js` once.
- The page in Discord's settings reuses a hidden page and the rows of the Developer page. Its functions are found by the texts and calls in them, and the code that makes a row has to be exactly as expected. The cards and the search box come from the page with authorized apps in the same way, and without those the page is a plain list. If anything else is different, Discord's settings stay as they are and the settings window still works.
- Plugins only see requests to Discord's API, without headers, and never ones with a password or login code.

`pnpm test:phoenixLoader` tests all of this on a small program that sends requests like Phoenix does, without starting Discord. `cargo test` in `native/phoenix` checks whether the installed versions of Phoenix are supported.

## Adding a plugin

- `index.ts` lists the included plugins.
- `compat/` replaces the Vencord modules that depend on Discord's web app. A plugin from `src/plugins` can be added as is if it only imports those, `@utils/types` and `@utils/constants`. The build fails if it needs anything else.
- `plugins/` has the plugins that needed a rewrite. `definePhoenixPlugin` takes the regular plugin fields, plus `gateway` for gateway event hooks and `setup` for everything else the runtime offers.
- `pluginHelp.json` has the explanation of every plugin for the settings. The build fails if one is missing.
- `patches`, `flux`, `contextMenus` and all React components are ignored, because Phoenix has nothing to apply them to.

`pnpm test:phoenix` runs the build against a mock of the loader.
