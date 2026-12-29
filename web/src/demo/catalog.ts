/** The made-up records of the public demo, and what made-up peers share of them. */
import type { CandidateDto, QualityTierDto, ScopeDto } from "@/shared/ipc";

import data from "./records.json";

export type DemoRecord = {
  slug: string;
  artist: string;
  title: string;
  year: number;
  genre: string;
  style: string;
  label: string;
  cat: string;
  format: string;
  tracks: string[];
  scope: ScopeDto;
  start: "complete" | "found" | "downloading" | "hunting" | "new";
  filed: number;
  /** What the peers hold: everything in FLAC, a mix, only a low MP3, a wrong version, nothing… */
  sources: "rich" | "mix" | "mp3" | "floor" | "length" | "fake" | "queue" | "none";
};

export const records = data as DemoRecord[];

export const coverOf = (record: DemoRecord) => `covers/${record.slug}.webp`;

/** A stable length per track, between 3 and 8 minutes. */
export const secondsOf = (record: DemoRecord, index: number) =>
  180 + ((record.year * 7 + index * 97 + record.title.length * 31) % 300);

const extensionOf = (tier: QualityTierDto) =>
  tier === "wav" || tier === "flac" ? tier : tier === "alac" ? "m4a" : "mp3";

const bytesPerSecondOfMusic: Record<QualityTierDto, number> = {
  wav: 176_400,
  flac: 101_000,
  alac: 104_000,
  mp3_320: 40_000,
  mp3_low: 24_000,
  other: 20_000,
};

type Folder = {
  peer: string;
  path: string;
  tier: QualityTierDto;
  holds: (index: number, count: number) => boolean;
  speed: number;
  queue?: number;
  /** Seconds the files differ from Discogs, and how much of their claimed size they weigh. */
  offBy?: number;
  weight?: number;
};

const all = () => true;

const shares: Record<DemoRecord["sources"], Folder[]> = {
  rich: [
    { peer: "wax.cabinet", path: "Vinyl rips", tier: "flac", holds: all, speed: 2_900_000 },
    { peer: "sidechain-sue", path: "mp3", tier: "mp3_320", holds: all, speed: 3_400_000 },
    { peer: "nightbus", path: "singles", tier: "flac", holds: (index) => index < 2, speed: 1_800_000 },
  ],
  mix: [
    { peer: "sidechain-sue", path: "mp3", tier: "mp3_320", holds: all, speed: 2_800_000 },
    { peer: "wax.cabinet", path: "Vinyl rips", tier: "flac", holds: (i, n) => i < n * 0.6, speed: 1_900_000 },
    { peer: "nightbus", path: "singles", tier: "flac", holds: (index) => index === 1, speed: 3_000_000 },
    { peer: "tapehead71", path: "cassette", tier: "mp3_low", holds: all, speed: 300_000 },
  ],
  mp3: [
    { peer: "sidechain-sue", path: "mp3", tier: "mp3_320", holds: all, speed: 2_800_000 },
    { peer: "tapehead71", path: "cassette", tier: "mp3_low", holds: all, speed: 300_000 },
  ],
  floor: [{ peer: "tapehead71", path: "cassette", tier: "mp3_low", holds: all, speed: 640_000 }],
  length: [{ peer: "radio.ghost", path: "edits", tier: "mp3_320", holds: all, speed: 1_400_000, offBy: -74 }],
  fake: [
    { peer: "too-good-88", path: "HQ", tier: "mp3_320", holds: all, speed: 5_200_000, weight: 0.42 },
    { peer: "crate.moth", path: "FLAC", tier: "flac", holds: all, speed: 1_700_000 },
  ],
  queue: [
    { peer: "endless-queue", path: "music", tier: "flac", holds: all, speed: 900_000, queue: 41 },
    { peer: "crate.moth", path: "FLAC", tier: "flac", holds: all, speed: 2_100_000 },
  ],
  none: [],
};

/** The folders a search brings back for a record, before the user's floor and order are applied. */
export const foldersFor = (record: DemoRecord): CandidateDto[] =>
  shares[record.sources].map((folder) => {
    const directory = `${folder.path}\\${record.artist} - ${record.title}`;
    const lossless = folder.tier === "flac" || folder.tier === "wav" || folder.tier === "alac";
    const tracks = record.tracks.map((title, index) => {
      if (!folder.holds(index, record.tracks.length)) {
        return null;
      }
      const seconds = secondsOf(record, index) + (folder.offBy ?? 0);
      return {
        path: `${directory}\\${String(index + 1).padStart(2, "0")} ${title}.${extensionOf(folder.tier)}`,
        size: Math.round(seconds * bytesPerSecondOfMusic[folder.tier] * (folder.weight ?? 1)),
        extension: extensionOf(folder.tier),
        bitRate: lossless ? null : folder.tier === "mp3_low" ? 192 : 320,
        bitDepth: lossless ? 16 : null,
        sampleRate: lossless ? 44_100 : null,
        lengthSecs: seconds,
      };
    });
    const covers = tracks.map((file) => file !== null);
    const files = covers.filter(Boolean).length;
    const suspect = folder.weight !== undefined;
    return {
      peer: folder.peer,
      directory,
      foundBy: { kind: "release_search" },
      tier: folder.tier,
      check: suspect ? "suspect" : "clean",
      flaggedFiles: suspect ? files : 0,
      files,
      covers,
      tracks,
      extras: 0,
      // More than five seconds away from Discogs is another version of the track.
      verified: covers.map((has) => has && Math.abs(folder.offBy ?? 0) <= 5),
      belowFloor: false,
      partial: false,
      freeSlot: folder.queue === undefined,
      queueBurns: 0,
      uploadSpeed: folder.speed,
      queueLength: folder.queue ?? 0,
    };
  });
