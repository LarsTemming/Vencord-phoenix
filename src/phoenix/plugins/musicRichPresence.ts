/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

import { definePluginSettings } from "@api/Settings";
import { Devs } from "@utils/constants";
import { Logger } from "@utils/Logger";
import { OptionType } from "@utils/types";
import { ActivityStatusDisplayType, ActivityType } from "@vencord/discord-types/enums";

import { definePhoenixPlugin, LocalActivity } from "../runtime";
import { clip, toLine, toLink } from "./activityText";

const logger = new Logger("MusicRichPresence");

// The same as the regular plugin
const DISCORD_APP_ID = "1108588077900898414";
const LASTFM_PLACEHOLDER_IMAGE_HASH = "2a96cbd8b46e442fc41c2b86b821562f";
// ListenBrainz and MusicBrainz want to know the name and version of a program, and where to reach its makers
const USER_AGENT = "VencordPhoenix/0.1.0 ( https://github.com/LarsTemming/Vencord-phoenix )";
const UPDATE_INTERVAL = 16_000;

interface Track {
    name: string;
    artist: string;
    album?: string;
    trackURL?: string;
    artistURL?: string;
    albumURL?: string;
    imageURL?: string;
    serviceName?: string;
}

const settings = definePluginSettings({
    scrobblerBackend: {
        description: "The scrobbler backend to use.",
        type: OptionType.SELECT,
        options: [
            { label: "Last.FM", value: "lastfm", default: true },
            { label: "ListenBrainz", value: "listenbrainz" }
        ]
    },
    username: {
        description: "Username",
        type: OptionType.STRING,
        default: ""
    },
    apiKey: {
        displayName: "API Key",
        description: "Last.fm API key, which Last.FM requires. ListenBrainz works without one",
        type: OptionType.STRING,
        default: ""
    },
    shareUsername: {
        description: "Show link to scrobbler profile",
        type: OptionType.BOOLEAN,
        default: false
    },
    clickableLinks: {
        description: "Make track, artist and album names clickable links",
        type: OptionType.BOOLEAN,
        default: true
    },
    statusName: {
        description: "Custom status text. You can use the following variables: {artist} | {album} | {title}",
        type: OptionType.STRING,
        default: "some music"
    },
    statusDisplayType: {
        description: "Show the track / artist name in the member list",
        type: OptionType.SELECT,
        options: [
            { label: "Don't show (shows generic listening message)", value: "off" },
            { label: "Show artist name", value: "artist", default: true },
            { label: "Show track name", value: "track" }
        ]
    },
    nameFormat: {
        description: "Show name of song and artist in status name",
        type: OptionType.SELECT,
        options: [
            { label: "Use custom status name", value: "status-name", default: true },
            { label: "Use music service name (falls back to custom status text)", value: "service-name" },
            { label: "Use format 'artist - song'", value: "artist-first" },
            { label: "Use format 'song - artist'", value: "song-first" },
            { label: "Use artist name only", value: "artist" },
            { label: "Use song name only", value: "song" },
            { label: "Use album name (falls back to custom status text if song has no album)", value: "album" }
        ]
    },
    useListeningStatus: {
        description: 'Show "Listening to" status instead of "Playing"',
        type: OptionType.BOOLEAN,
        default: false
    },
    missingArt: {
        description: "When album or album art is missing",
        type: OptionType.SELECT,
        options: [
            { label: "Use large scrobbler logo", value: "logo", default: true },
            { label: "Use generic placeholder", value: "placeholder" }
        ]
    },
    showLogo: {
        displayName: "Show Scrobbler Logo",
        description: "Show the scrobbler service logo by the album cover",
        type: OptionType.BOOLEAN,
        default: true
    },
    showAlbumCover: {
        description: "Show album cover. Disabling this will display a placeholder. Useful if your music has inappropriate art",
        type: OptionType.BOOLEAN,
        default: true
    }
});

const encodePath = (...parts: string[]) => parts.map(encodeURIComponent).join("/");

async function getJson(service: string, url: string) {
    let response: Awaited<ReturnType<typeof phoenix.fetch>>;
    try {
        response = await phoenix.fetch(url, { headers: { "User-Agent": USER_AGENT } });
    } catch {
        // The error has the address, and with that your name and API key, which don't belong in the log
        throw new Error(`${service} can't be reached`);
    }
    if (!response.ok) throw new Error(`${service} answered with status ${response.status}`);
    return response.json();
}

async function getLastFmTrack(username: string): Promise<Track | undefined> {
    const apiKey = settings.store.apiKey.trim();
    if (!apiKey) throw new Error("Last.FM needs an API key, see the settings window");

    const query = `method=user.getrecenttracks&limit=1&format=json&api_key=${encodeURIComponent(apiKey)}&user=${encodeURIComponent(username)}`;
    const { recenttracks } = await getJson("Last.FM", `https://ws.audioscrobbler.com/2.0/?${query}`);
    // It is an object instead of a list if there is only one
    const track = [recenttracks?.track].flat()[0];
    if (track?.["@attr"]?.nowplaying !== "true") return;

    const artist: string = track.artist?.["#text"];
    const album: string = track.album?.["#text"];
    const image: string | undefined = track.image?.find((image: { size: string; }) => image.size === "large")?.["#text"];
    return {
        name: track.name || "Unknown",
        artist: artist || "Unknown",
        album,
        trackURL: track.url,
        artistURL: artist && `https://www.last.fm/music/${encodePath(artist)}`,
        albumURL: artist && album && `https://www.last.fm/music/${encodePath(artist, album)}`,
        imageURL: image?.includes(LASTFM_PLACEHOLDER_IMAGE_HASH) ? undefined : image
    };
}

type TrackLinks = Pick<Track, "album" | "trackURL" | "artistURL" | "albumURL" | "imageURL">;

async function getCover(releaseId?: string, releaseGroupId?: string) {
    for (const path of [releaseId && `release/${releaseId}`, releaseGroupId && `release-group/${releaseGroupId}`]) {
        if (!path) continue;
        // Many albums have no cover there
        const cover = await getJson("Cover Art Archive", `https://coverartarchive.org/${path}`).catch(() => undefined);
        const url: string | undefined = cover?.images?.[0]?.thumbnails?.large;
        if (url) return url.replace(/^http:/, "https:");
    }
}

/** Players can send the IDs of a track along. Without those, MusicBrainz has to search for its name */
async function findLinks({ track_name, artist_name, release_name, additional_info = {} }: any): Promise<TrackLinks> {
    let { recording_mbid, artist_mbids: [artistId] = [], release_mbid, release_group_mbid } = additional_info;
    let album: string | undefined;

    if (!recording_mbid) {
        const quote = (text: string) => `"${text.replace(/["\\]/g, "\\$&")}"`;
        const search = `artist:${quote(artist_name)} AND recording:${quote(track_name)}${release_name ? ` AND release:${quote(release_name)}` : ""}`;
        const { recordings } = await getJson("MusicBrainz", `https://musicbrainz.org/ws/2/recording/?fmt=json&limit=1&query=${encodeURIComponent(search)}`);
        const recording = recordings?.[0];
        if (!recording) return {};

        const release = recording.releases?.find(({ title }: { title: string; }) => title === release_name) ?? recording.releases?.[0];
        recording_mbid = recording.id;
        artistId = recording["artist-credit"]?.[0]?.artist?.id;
        release_mbid = release?.id;
        release_group_mbid = release?.["release-group"]?.id;
        album = release?.title;
    }

    const link = (kind: string, id: string | undefined) => id && `https://listenbrainz.org/${kind}/${id}/`;
    return {
        album,
        trackURL: link("track", recording_mbid),
        artistURL: link("artist", artistId),
        albumURL: link("release", release_mbid) ?? link("release-group", release_group_mbid),
        imageURL: await getCover(release_mbid, release_group_mbid)
    };
}

let lastLinks: { track: string; links: TrackLinks; } | undefined;

async function getListenBrainzTrack(username: string): Promise<Track | undefined> {
    const { payload } = await getJson("ListenBrainz", `https://api.listenbrainz.org/1/user/${encodePath(username)}/playing-now`);
    const listen = payload?.listens?.[0];
    const metadata = listen?.playing_now && listen.track_metadata;
    if (!metadata?.track_name) return;

    // Only once for each track, unless MusicBrainz is too busy, which is often
    const track = JSON.stringify([metadata.track_name, metadata.artist_name, metadata.release_name]);
    if (lastLinks?.track !== track) {
        lastLinks = undefined;
        try {
            lastLinks = { track, links: await findLinks(metadata) };
        } catch (e) {
            logger.debug("Could not find the links and cover of a track yet", e);
        }
    }

    const links = lastLinks?.links ?? {};
    return {
        ...links,
        name: metadata.track_name,
        artist: metadata.artist_name || "Unknown",
        album: metadata.release_name || links.album,
        serviceName: metadata.additional_info?.music_service_name || metadata.additional_info?.submission_client
    };
}

const Scrobblers = {
    lastfm: { name: "Last.FM", getTrack: getLastFmTrack, profile: "https://www.last.fm/user/" },
    listenbrainz: { name: "ListenBrainz", getTrack: getListenBrainzTrack, profile: "https://listenbrainz.org/user/" }
};

function getStatusName({ name, artist, album, serviceName }: Track) {
    const { nameFormat, statusName } = settings.store;
    const custom = statusName.replace(/{(artist|album|title)}/g, (_, variable) => ({ artist, album, title: name })[variable as string] ?? "");
    switch (nameFormat) {
        case "artist-first": return `${artist} - ${name}`;
        case "song-first": return `${name} - ${artist}`;
        case "artist": return artist;
        case "song": return name;
        case "album": return album || custom;
        case "service-name": return serviceName || custom;
        default: return custom;
    }
}

function createActivity(track: Track, username: string): LocalActivity {
    const { scrobblerBackend, shareUsername, clickableLinks, statusDisplayType, useListeningStatus, missingArt, showLogo, showAlbumCover } = settings.store;
    const { name, profile } = Scrobblers[scrobblerBackend];

    const cover = showAlbumCover ? toLink(track.imageURL, 300) : undefined;
    const image = cover ?? (missingArt === "placeholder" ? "placeholder" : undefined);
    const link = (url: string | undefined) => clickableLinks ? toLink(url) : undefined;

    return {
        application_id: DISCORD_APP_ID,
        type: useListeningStatus ? ActivityType.LISTENING : ActivityType.PLAYING,
        name: toLine(getStatusName(track)),
        details: toLine(track.name),
        details_url: link(track.trackURL),
        state: toLine(track.artist),
        state_url: link(track.artistURL),
        status_display_type: {
            off: ActivityStatusDisplayType.NAME,
            artist: ActivityStatusDisplayType.STATE,
            track: ActivityStatusDisplayType.DETAILS
        }[statusDisplayType],
        assets: {
            large_image: image ?? `${scrobblerBackend}-large`,
            large_text: toLine(track.album),
            large_url: track.album ? link(track.albumURL) : undefined,
            ...image && showLogo && { small_image: `${scrobblerBackend}-small`, small_text: name }
        },
        buttons: shareUsername ? [{ label: clip(`${name} Profile`, 32), url: `${profile}${encodePath(username)}` }] : undefined
    };
}

let run = 0;
let lastProblem: string | undefined;

async function getActivity() {
    const username = settings.store.username.trim();
    if (!username) return;

    try {
        const track = await Scrobblers[settings.store.scrobblerBackend].getTrack(username);
        lastProblem = undefined;
        return track && createActivity(track, username);
    } catch (e) {
        // Not every 16 seconds
        const problem = e instanceof Error ? e.message : String(e);
        if (problem !== lastProblem) logger.error("Could not find out what is playing:", problem);
        lastProblem = problem;
    }
}

export default definePhoenixPlugin({
    name: "MusicRichPresence",
    description: "Rich Presence for Last.FM/Listenbrainz",
    authors: [Devs.Rini, Devs.Ven, Devs.angelcube, Devs.RuiNtD, Devs.blahajZip, Devs.archeruwu],
    settings,
    async start() {
        const current = ++run;
        while (current === run) {
            const activity = await getActivity();
            if (current !== run) return;
            phoenix.setActivity("MusicRichPresence", activity);
            await phoenix.sleep(UPDATE_INTERVAL);
        }
    },
    stop() {
        run++;
        lastLinks = lastProblem = undefined;
        phoenix.setActivity("MusicRichPresence");
    }
});
