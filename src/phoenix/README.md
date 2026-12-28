# Vencord for Discord Phoenix

Phoenix is Discord's native client. It is a compiled Rust app without Electron, webpack or React, so the regular Vencord build can't be injected into it. This folder has a separate build that brings Vencord's plugin API and a selection of its plugins to Phoenix.

It does not load itself into Discord. It is a plugin for [Sunbird](https://github.com/sunbird-tools/sunbird), a third-party mod loader for Phoenix that runs JavaScript plugins in QuickJS.

Client mods are against Discord's Terms of Service.

## Build and install

```sh
pnpm install
pnpm buildPhoenix
```

This needs pnpm 12. With an older version, use `npx pnpm@12.29.0` in place of `pnpm`.

1. Install Sunbird and start Discord through it.
2. Open Settings → Sunbird → Plugins, press **+ File** and pick `dist/phoenix/vencord.js`.
3. Turn on the plugins you want on the plugin's settings page. Like in regular Vencord, everything except NoTrack is off by default.

Sunbird has its own versions of some of these plugins, such as `clear-urls` and `silent-typing`. Only turn on one of the two.

## Plugins

| Plugin | Differences from regular Vencord |
| --- | --- |
| ClearURLs, FriendInvites | None, these run the same source file. Command names use dashes, like `/create-friend-invite` |
| Unindent | Runs the same source file, but only changes messages you send, not ones you receive |
| CopyUserURLs, DisableCallIdle, PlainFolderIcon | None |
| CustomCommands | Tags are created with `/tags create` instead of a popup. Tags are not imported from regular Vencord |
| MessageLogger | Edits and deletions are shown below the message. No history popup, delete styles or attachment logging |
| NoPendingCount | Can't hide the Nitro offers count |
| NoReplyMention | Always disables the ping. No user or role lists, and holding shift does nothing |
| NoTrack | Blocks analytics and metrics requests. Does not block crash reports |
| SendTimestamps | Only the text shortcut, no date picker |
| SilentMessageToggle, SilentTyping | None, apart from the missing chat bar context menu option |
| TextReplace | Rules are written as text, one `find => replace` per line |
| UnsuppressEmbeds | Does not check whether you have permission first |
| ViewIcons | Only makes opened avatars copyable and saveable |
| ViewRaw | Only for messages |

## Adding a plugin

- `index.ts` lists the included plugins.
- `compat/` replaces the Vencord modules that depend on Discord's web app. A plugin from `src/plugins` can be added as is if it only imports those, `@utils/types` and `@utils/constants`. The build fails if it needs anything else.
- `plugins/` has the plugins that needed a rewrite. `definePhoenixPlugin` takes the regular plugin fields, plus `gateway` for gateway event hooks and `setup` for everything else the runtime offers.
- `patches`, `flux`, `contextMenus` and all React components are ignored, because Phoenix has nothing to apply them to.

`pnpm test:phoenix` runs the build against a mock of the runtime.
