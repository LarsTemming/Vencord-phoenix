/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import type { PluginDef } from "@utils/types";
import type { ActivityStatusDisplayType, ActivityType } from "@vencord/discord-types/enums";

// What plugins can use of Phoenix. The loader in native/phoenix provides it, see host.js there

export interface Remover {
    (): void;
    update?(id?: string): void;
}

export type Cleanup = (() => void) | undefined;

export interface UiContext {
    channelId: string | null;
    currentUserId: string | null;
}

interface EmbedMedia {
    url: string;
    proxy_url?: string;
    width?: number;
    height?: number;
}

export interface PhoenixEmbed {
    type?: string;
    color?: number;
    description?: string;
    timestamp?: string;
    author?: { name: string; icon_url?: string; proxy_icon_url?: string; };
    footer?: { text: string; };
    image?: EmbedMedia;
    thumbnail?: EmbedMedia;
}

export interface PhoenixMessage {
    id: string;
    channel_id: string;
    channel_type?: number;
    guild_id?: string;
    content: string;
    flags?: number;
    nonce?: string | number;
    embeds?: PhoenixEmbed[];
    timestamp?: string;
    mentions?: { id: string; }[];
    mention_everyone?: boolean;
    author: { id: string; username: string; global_name?: string | null; avatar?: string | null; bot?: boolean; };
    webhook_id?: string;
    /** The author's, in servers */
    member?: { roles: string[]; };
    attachments?: (EmbedMedia & { content_type?: string; filename?: string; size?: number; })[];
}

/** What the hooks for `messagesLoaded` get: a part of the history of a channel, or a list like that of your mentions */
export interface LoadedMessages {
    messages: PhoenixMessage[];
}

export interface MessageContext extends UiContext {
    messageId: string;
    message?: PhoenixMessage;
}

export interface GatewayHooks<P = any> {
    /** Return false to drop the event, which the loader does not support yet, or a payload to replace it */
    before?(payload: P): P | false | void;
    after?(payload: P, ok: boolean): void;
}

export interface InterceptedRequest {
    readonly method: string;
    /** Relative to the API base, for example /channels/123/messages */
    readonly path: string;
    readonly body: string;
}

type RequestResult = false | { body: string; } | { response: { status: number; body?: string; }; } | void;

interface RequestFilter {
    method?: string;
    pathPrefix?: string;
    pathSuffix?: string;
    pathIncludes?: string;
}

interface RuntimeResponse {
    readonly status: number;
    readonly ok: boolean;
    text(): string;
    json<T = any>(): T;
}

interface RequestInit {
    method?: string;
    headers?: Record<string, string>;
    body?: string | object;
}

/** Discord allows 2 to 128 characters for texts, and 256 for links */
export interface LocalActivity {
    application_id: string;
    type?: ActivityType;
    /** The name of the application if this is missing */
    name?: string;
    details?: string;
    details_url?: string;
    state?: string;
    state_url?: string;
    status_display_type?: ActivityStatusDisplayType;
    /** In seconds */
    timestamps?: { start?: number; end?: number; };
    /** Images are links, or names of images that the application has */
    assets?: Partial<Record<`${"large" | "small"}_${"image" | "text" | "url"}`, string>>;
    buttons?: { label: string; url: string; }[];
    party?: { size: [current: number, max: number]; };
}

export interface ComposerButton {
    (): void;
    update(patch: { label?: string; tint?: number | null; }): void;
}

export interface RuntimeCommandOption {
    name: string;
    description?: string;
    type?: string;
    required?: boolean;
    choices?: { name: string; value: string | number; }[];
}

export interface RuntimeCommandContext extends UiContext {
    options?: Record<string, any>;
    subcommand?: string[];
}

export type CopyText = string | (() => Promise<string>);

export interface PhoenixRuntime {
    readonly platform: string;
    /** `messagesLoaded` is for messages that Phoenix downloads. It is missing if the loader doesn't know how this build does that */
    readonly gateway: Record<string, object | undefined>;
    hook(event: object, hooks: GatewayHooks): void;
    enqueue(event: object, payload: object): void;
    /** For `before` hooks, to return an event of another type */
    replaceEvent?(event: object, payload: object): any;
    here?(): { channelId: string | null; guildId: string | null; userId: string | null; };
    onUnload(cleanup: () => void): void;
    sleep(ms: number): Promise<void>;
    fetch(url: string, init?: RequestInit): Promise<RuntimeResponse>;
    readonly log: Record<"debug" | "info" | "warn" | "error", (...args: unknown[]) => void>;
    readonly storage: {
        get<T>(key: string): T | undefined;
        set(key: string, value: unknown): void;
    };
    readonly settings: {
        define(schema: Record<string, object>): Record<string, any>;
        requestRestart(): void;
    };
    readonly messages: {
        addLocal(channelId: string, content: string, options?: { author?: string; embeds?: any[]; }): string;
        onSend(interceptor: (text: string, ctx: UiContext) => string | false | void): Remover;
    };
    readonly discord: {
        onRequest(filter: RequestFilter, handler: (req: InterceptedRequest) => RequestResult | Promise<RequestResult>): Remover;
        request(path: string, init?: RequestInit): Promise<RuntimeResponse>;
    };
    /** Shows an activity on your profile like games do, one for each plugin. Removes it if `activity` is missing */
    setActivity(plugin: string, activity?: LocalActivity): void;
    /** Missing until the loader can add commands to Phoenix */
    readonly commands?: {
        register(options: {
            name: string;
            description?: string;
            options?: RuntimeCommandOption[];
            subcommands?: { name: string; description?: string; options?: RuntimeCommandOption[]; }[];
            execute(args: string, ctx: RuntimeCommandContext): unknown;
        }): Remover;
        list(): { name: string; }[];
    };
    /** Missing if the loader doesn't know the bar of buttons for messages in this Phoenix build */
    readonly messageButtons?: {
        /**
         * Adds a button that copies text to the bar you get by hovering over a message. It is left out if `text` returns nothing.
         * A function that it returns runs after a click.
         * `icon` is the name of one of Phoenix's icons, like "MagnifyingGlass"
         */
        addCopy(options: { label: string; icon: string; text(messageId: string): CopyText | undefined; }): Remover;
    };
    /** Always shows the buttons that need shift, except for "Delete". Missing if the loader doesn't know those of this Phoenix build */
    showAllMessageButtons?(): Remover;
    /** Missing if the loader doesn't know the timers of this Phoenix build */
    disableCallIdle?(timer: "dmCall" | "guildAfk"): Remover;
    /** Missing if the loader doesn't know the buttons above the direct messages in this Phoenix build */
    hideCount?(count: "friendRequests" | "messageRequests"): Remover;
    /** Missing if the loader doesn't know the list of servers in this Phoenix build */
    plainFolderIcons?(): Remover;
    /**
     * Adds a "Translate" button to messages, which shows the returned text in the message until you revert it.
     * `language` is Discord's, like "en-US". Missing if the loader doesn't know the translations of this Phoenix build
     */
    translateMessages?(translate: (text: string, language: string) => Promise<string>): Remover;
    /** Missing until the loader can change the rest of Phoenix's interface */
    readonly ui: {
        addComposerButton(options: { icon: string; label: string; tint?: number; onPress(ctx: UiContext): void; }): ComposerButton;
        addMessageAccessory(options: {
            render(ctx: MessageContext): { text: string; color?: number; tint?: number; } | undefined;
        }): Remover;
        addMessageAction(options: {
            label: string;
            danger?: boolean;
            visible?(ctx: MessageContext): boolean;
            onPress(ctx: MessageContext): void;
        }): Remover;
        toast(text: string): void;
    };
}

declare global {
    const phoenix: PhoenixRuntime;
}

export interface PhoenixPlugin extends PluginDef {
    /** Whether its gateway hooks change the text of messages. They then run first, so that other plugins don't mistake that for an edit */
    changesContent?: boolean;
    /** Hooks for gateway events, keyed by the runtime's event names. Only run while the plugin is enabled */
    gateway?: Record<string, GatewayHooks>;
    /** Register runtime features here. Everything returned is removed when the plugin is disabled */
    setup?(): Cleanup[];
}

export function definePhoenixPlugin<P extends PhoenixPlugin>(plugin: P) {
    return plugin;
}
