/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

// QuickJS only provides the ECMAScript standard library. These cover the web APIs that shared plugins use

class SearchParams {
    private segments: string[];

    constructor(search: string) {
        this.segments = search.replace(/^\?/, "").split("&").filter(Boolean);
    }

    private static decode(str: string) {
        try {
            return decodeURIComponent(str.replaceAll("+", " "));
        } catch {
            return str;
        }
    }

    private static parse(segment: string): [string, string] {
        const [key, ...value] = segment.split("=");
        return [SearchParams.decode(key), SearchParams.decode(value.join("="))];
    }

    entries() {
        return this.segments.map(SearchParams.parse)[Symbol.iterator]();
    }

    [Symbol.iterator]() {
        return this.entries();
    }

    forEach(callback: (value: string, key: string) => void) {
        for (const [key, value] of this.entries()) callback(value, key);
    }

    get(name: string) {
        return [...this.entries()].find(([key]) => key === name)?.[1] ?? null;
    }

    has(name: string) {
        return this.get(name) !== null;
    }

    delete(name: string) {
        this.segments = this.segments.filter(segment => SearchParams.parse(segment)[0] !== name);
    }

    // Keeps the original encoding so that untouched parameters stay exactly as the user typed them
    toString() {
        return this.segments.join("&");
    }
}

const UrlRegex = /^([a-z][a-z\d+.-]*:)\/\/([^/?#\s]+)([^?#\s]*)(\?[^#\s]*)?(#\S*)?$/i;

class SimpleUrl {
    protocol: string;
    host: string;
    pathname: string;
    hash: string;
    searchParams: SearchParams;

    constructor(url: string) {
        const match = UrlRegex.exec(url);
        if (!match) throw new TypeError(`Invalid URL: ${url}`);

        this.protocol = match[1].toLowerCase();
        this.host = match[2];
        this.pathname = match[3] || "/";
        this.searchParams = new SearchParams(match[4] ?? "");
        this.hash = match[5] ?? "";
    }

    get search() {
        const search = this.searchParams.toString();
        return search && `?${search}`;
    }

    get href() {
        return `${this.protocol}//${this.host}${this.pathname}${this.search}${this.hash}`;
    }

    toString() {
        return this.href;
    }
}

async function runtimeFetch(url: string, init?: any) {
    const res = await phoenix.fetch(url, init);
    return {
        ok: res.ok,
        status: res.status,
        text: async () => res.text(),
        json: async () => res.json()
    };
}

const globals = globalThis as Record<string, any>;

const Platforms: Record<string, string> = { windows: "Win32", macos: "MacIntel", linux: "Linux x86_64" };

globals.navigator ??= { platform: Platforms[phoenix.platform] ?? "", userAgent: "" };
globals.URL ??= SimpleUrl;
globals.fetch ??= runtimeFetch;
globals.console ??= { ...phoenix.log, log: phoenix.log.info };
