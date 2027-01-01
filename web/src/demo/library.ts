/** The demo's Maintenance page: a scan with a few honest findings, and fixes that make them go away. */
import {
  events,
  type HealthRowDto,
  type MaintenanceAppliedDto,
  type MaintenanceApplyOptions,
  type MaintenanceDto,
} from "@/shared/ipc";

import { coverOf } from "./catalog";
import { folderOf, now, world, type DemoRelease } from "./world";

type Finding = { slug: string; track: number; class: string; file?: string; tag?: string };

let findings: Finding[] = [
  { slug: "kiln-gospel", track: 1, class: "name_wrong", file: "Track02.flac" },
  { slug: "salt-suite", track: 2, class: "name_wrong", file: "03_pilots_daughter_(vinyl rip).flac" },
  { slug: "last-platform", track: 3, class: "name_wrong", file: "nb88-sleeper-FINAL.flac" },
  { slug: "dub-cartography", track: 0, class: "name_wrong", file: "A1.flac" },
  { slug: "vespers", track: 3, class: "tag_wrong", tag: "vespers (master 2)" },
  { slug: "glaswerk", track: 0, class: "tag_wrong", tag: "Track 1" },
  { slug: "soft-geometry", track: 4, class: "tag_wrong", tag: "paper plane [www]" },
  { slug: "dust-season", track: 2, class: "missing_file" },
];
/** One song filed for two tracks, which an old version could do. */
let shared = [{ slug: "vespers", tracks: [0, 1] }];
let doubles = [{ slug: "signal-loss", track: 2, copy: "Dropout (1).mp3" }];

const bySlug = (slug: string) => {
  const release = world.releases.find((each) => each.record.slug === slug);
  if (!release) {
    throw new Error(`no demo record called ${slug}`);
  }
  return release;
};

const trackAt = (release: DemoRelease, index: number) => {
  const track = release.tracks[index];
  if (!track) {
    throw new Error(`no track ${String(index)} on ${release.record.slug}`);
  }
  return track;
};

const rowOf = (finding: Finding): HealthRowDto => {
  const release = bySlug(finding.slug);
  const track = trackAt(release, finding.track);
  const file = finding.file ?? `${track.title}.flac`;
  return {
    release: release.id,
    artist: release.record.artist,
    album: release.record.title,
    position: track.position,
    stored: track.title,
    tagTitle: finding.tag ?? track.title,
    tagTrack: track.position,
    file,
    path: `${folderOf(release.record)}/${file}`,
    class: finding.class,
  };
};

export const scanResult = (only: number | null = null): MaintenanceDto => {
  const found = findings.map(rowOf).filter((row) => only === null || row.release === only);
  const rows = world.settings.libraryHandoff ? found.filter((row) => row.class !== "missing_file") : found;
  const filed = world.releases
    .filter((release) => only === null || release.id === only)
    .flatMap((release) => release.tracks.filter((track) => track.filed !== null)).length;
  const count = (name: string) => rows.filter((row) => row.class === name).length;
  return {
    health: {
      summary: {
        filed,
        agree: filed - found.length,
        nameWrong: count("name_wrong"),
        titleWrong: 0,
        tagWrong: count("tag_wrong"),
        noTitleTag: 0,
        disagree: 0,
        missingFile: count("missing_file"),
        unreadable: 0,
      },
      rows,
      missingOnDisk: [],
      untracked: [],
      extraCopies: [],
      duplicates: doubles
        .map(({ slug, track, copy }) => {
          const release = bySlug(slug);
          const { position, title } = trackAt(release, track);
          const folder = folderOf(release.record);
          return {
            release: release.id,
            title,
            copies: 2,
            creditedVariant: false,
            copyPaths: [
              { position, path: `${folder}/${title}.flac` },
              { position, path: `${folder}/${copy}` },
            ],
          };
        })
        .filter((double) => only === null || double.release === only),
      shared: shared
        .map(({ slug, tracks }) => {
          const release = bySlug(slug);
          const { artist, title: album } = release.record;
          const of = tracks.map((track) => trackAt(release, track));
          return {
            path: `${folderOf(release.record)}/${of[0]?.title ?? ""}.flac`,
            tracks: of.map(({ position, title }) => ({
              release: release.id,
              artist,
              album,
              position,
              title,
            })),
          };
        })
        .filter((file) => only === null || file.tracks.some((track) => track.release === only)),
      orphanFolders: [],
      deleteLogPath: "/Music/library-deletes.tsv",
      renameLogPath: "/Music/library-renames.tsv",
      thumbs: world.releases.map((release) => ({ release: release.id, thumbUrl: coverOf(release.record) })),
    },
    tagChanges: count("tag_wrong"),
    deletions: doubles.length,
    reportPath: "/Music/maintenance.md",
    jsonPath: "/Music/maintenance.json",
    canceled: false,
    handedOver: found.length - rows.length,
  };
};

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A scan that takes a breath, so its progress can be seen. */
export const scan = async (only: number | null) => {
  const result = scanResult(only);
  const total = result.health.summary.filed;
  for (let step = 1; step <= 8; step += 1) {
    const done = Math.round((total * step) / 8);
    void events.maintenanceProgress.emit({
      op: "scan",
      phase: step < 7 ? "tags" : "health",
      done,
      total,
      status: "running",
    });
    await pause(160);
  }
  void events.maintenanceProgress.emit({ op: "scan", phase: "done", done: total, total, status: "done" });
  return result;
};

/** Settles one finding and says where the file is now. */
export const fix = (release: number, position: string): string => {
  const isIt = (finding: Finding) => {
    const row = rowOf(finding);
    return row.release === release && row.position === position;
  };
  findings = findings.filter((finding) => !isIt(finding));
  const givenAway = scanResult().health.shared?.some((file) =>
    file.tracks.some((track) => track.release === release && track.position === position),
  );
  if (givenAway) {
    shared = shared.filter(({ slug }) => bySlug(slug).id !== release);
  }
  const owner = world.releases.find((each) => each.id === release);
  const track = owner?.tracks.find((each) => each.position === position);
  return owner && track ? `${folderOf(owner.record)}/${track.title}.flac` : "";
};

export const dropDoubles = (release?: number) => {
  doubles = doubles.filter(({ slug }) => release !== undefined && bySlug(slug).id !== release);
};

export const applyAll = (options: MaintenanceApplyOptions): MaintenanceAppliedDto => {
  const settle = (name: string, asked = false) => {
    const done = asked ? findings.filter((finding) => finding.class === name).map(rowOf) : [];
    for (const { release, position } of done) {
      fix(release, position);
    }
    return done.map(({ release, position }) => ({ release, position }));
  };
  const copies = scanResult().health.duplicates.flatMap((group) => group.copyPaths?.slice(1) ?? []);
  const report = {
    tagged: settle("tag_wrong", options.retag),
    deleted: options.deleteCopies ? copies.map((copy) => copy.path) : [],
    cleared: settle("missing_file", options.clearStaleRefs),
    canceled: false,
    failed: [],
  };
  if (options.deleteCopies) {
    dropDoubles();
  }
  const { tagChanges, deletions } = scanResult();
  void events.maintenanceProgress.emit({ op: "apply", phase: "done", done: 1, total: 1, status: "done" });
  return { ...report, tagChangesLeft: tagChanges, deletionsLeft: deletions };
};

export const renameLog = () => `at\tfrom\tto\n${new Date(now()).toISOString()}\t(demo)\t(demo)\n`;
