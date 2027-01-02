import type { RouteLocationRaw } from "vue-router";

import { listLink } from "@/app/list-memory";
import { shortcutLabel } from "@/shared/command-key";
import { SOULSEEK_SAFETY } from "@/shared/settings/soulseek-safety";
import type { IconName } from "@/shared/ui/icons";

export const FAQ_CATEGORIES = [
  { key: "all", label: "All" },
  { key: "basics", label: "Getting started" },
  { key: "legal", label: "Legal & safety" },
  { key: "hunting", label: "Hunting & quality" },
  { key: "downloads", label: "Downloads & retries" },
  { key: "needs-you", label: "Needs you" },
  { key: "auto", label: "Auto" },
  { key: "library", label: "Library & folders" },
  { key: "settings", label: "Settings & recovery" },
] as const;

export type FaqCategory = (typeof FAQ_CATEGORIES)[number]["key"];
type FaqTopic = Exclude<FaqCategory, "all">;

type WorkflowStep = {
  step: string;
  title: string;
  icon: IconName;
  summary: string;
  to: RouteLocationRaw;
  linkLabel: string;
};

type FaqLink = {
  label: string;
  to: RouteLocationRaw;
};

type FaqEntry = {
  id: string;
  topic: FaqTopic;
  question: string;
  paragraphs: readonly string[];
  bullets?: readonly string[];
  links?: readonly FaqLink[];
  /** Extra keywords to help search match plain-language terms. */
  keywords?: string;
};

export const WORKFLOW_STEPS: readonly WorkflowStep[] = [
  {
    step: "1",
    title: "Browse",
    icon: "library",
    summary:
      "Sync your Discogs Collection, Wantlist, and Other records, then filter by status, genre, style, or decade.",
    to: listLink("library"),
    linkLabel: "Open Collection",
  },
  {
    step: "2",
    title: "Hunt",
    icon: "search",
    summary:
      "Start a hunt on one record or a filtered slice. Searches run in the background. Sources that meet your quality floor come first, then track coverage, then format.",
    to: { name: "hunts" },
    linkLabel: "Open Hunts",
  },
  {
    step: "3",
    title: "Download & File",
    icon: "download",
    summary:
      "Queue the best source and follow progress in Transfers. Finished albums are filed into your library as Artist - Album.",
    to: { name: "transfers" },
    linkLabel: "Open Transfers",
  },
  {
    step: "4",
    title: "Decide or Automate",
    icon: "clock",
    summary:
      "Step in only for edge cases in Needs you, or turn on Auto to hunt and download unattended within your rules.",
    to: { name: "auto" },
    linkLabel: "Open Auto",
  },
];

export const FAQ_ENTRIES: readonly FaqEntry[] = [
  // Getting started
  {
    id: "what-pages-are-for",
    topic: "basics",
    question: "What is each page in the sidebar for?",
    paragraphs: [
      "The sidebar is split into three working areas — Library, Hunt, and Needs you — plus Statistics, Help, and Settings at the bottom.",
    ],
    bullets: [
      "Library (Collection, Wantlist, Other, Maintenance): browse your synced Discogs records and maintain filed audio.",
      "Hunt (Active hunts, Manual search, Transfers, Handling, Auto): monitor running searches, type custom Soulseek queries, watch downloads, review automatic retries, and configure unattended automation.",
      "Needs you: the releases that require a human decision — broken writes, files the library cannot take, disagreeing sources, incomplete albums, exhausted retries, below-floor copies, or fuzzy matches.",
      "Settings → Soulseek: the connection status, as a green / orange / red light, with the engine and its account.",
    ],
    links: [
      { label: "Collection", to: listLink("library") },
      { label: "Active hunts", to: { name: "hunts" } },
      { label: "Needs you", to: { name: "needs-you" } },
      { label: "Soulseek settings", to: { name: "settings", query: { section: "soulseek" } } },
    ],
    keywords: "sidebar navigation pages overview map",
  },
  {
    id: "wantlist-and-other",
    topic: "basics",
    question: "How do Wantlist and Other differ from Collection?",
    paragraphs: [
      "Wantlist holds records you saved on Discogs but do not own yet; Other holds Discogs releases tracked outside both lists. Both sync alongside your Collection with the same Discogs connection.",
      "Wants are never counted in your Collection totals, and darksoulseek never writes back to Discogs. If you remove a want locally, the next sync restores it until you remove it on Discogs itself. Auto ignores your Wantlist by default until you turn on Include wantlist.",
    ],
    links: [
      { label: "Open Wantlist", to: listLink("wantlist") },
      { label: "Open Auto", to: { name: "auto" } },
    ],
    keywords: "discogs sync read only wantlist other",
  },
  {
    id: "manual-search",
    topic: "basics",
    question: "When should I use Manual search?",
    paragraphs: [
      "Use Manual search whenever you want to type your own Soulseek query directly — for example, an alternate spelling, catalog number, or compilation that a standard release hunt did not turn up.",
      "You can browse results immediately and optionally link what you find to a Discogs release so it files cleanly into your library.",
    ],
    links: [{ label: "Open Manual search", to: { name: "manual-search" } }],
    keywords: "custom query soulseek catalog number",
  },
  {
    id: "shortcuts",
    topic: "basics",
    question: "Is there a command palette?",
    paragraphs: [
      `Click Search in the sidebar, or press ${shortcutLabel("K")}, to open the command palette. Then type to jump straight to a release or a track in your library.`,
      "If it is not there, choose Search Soulseek under the results. Manual search opens and looks for the words you typed. You can also paste the link of a Discogs release: Manual search opens with that release linked.",
      "Press F8 to move to the newest notification. Escape dismisses it and takes you back to where you were.",
    ],
    keywords: "command palette keyboard shortcut cmd ctrl k jump soulseek f8 notification toast",
  },

  // Legal & safety
  {
    id: "soulseek-safe-and-legal",
    topic: "legal",
    ...SOULSEEK_SAFETY,
    keywords: "law piracy infringement p2p privacy virus malware buy artists",
  },

  // Hunting & quality
  {
    id: "how-ranking-works",
    topic: "hunting",
    question: "How are search results ranked?",
    paragraphs: [
      "Folders at or above your quality floor always come before folders below it. Among them, Discogs track coverage comes first, then your Format order: a folder that matches 8 of 8 tracks in MP3 320 beats a folder that only matches 1 track in FLAC.",
      "When two sources cover the same tracks, your Format order (WAV, FLAC, ALAC, MP3 320, Low MP3, Any other format — customizable in Settings → Quality) breaks the tie.",
    ],
    links: [{ label: "Quality settings", to: { name: "settings", query: { section: "quality" } } }],
    keywords: "rank order flac wav mp3 alac coverage tier",
  },
  {
    id: "quality-floor",
    topic: "hunting",
    question: "What happens when the only copies found are below my quality floor?",
    paragraphs: [
      "Your quality floor sets the lowest format the app will download automatically. If every copy found sits below that bar, the release moves to Needs you → Under your floor instead of downloading.",
      "Automation never crosses your floor: open the release and click Take anyway if you want that copy. The app does not search again by itself for a track it found below your floor. To look for a better copy, stop the hunt on the release page and start it again.",
    ],
    links: [
      { label: "Quality settings", to: { name: "settings", query: { section: "quality" } } },
      { label: "Needs you", to: { name: "needs-you", params: { lane: "under_your_floor" } } },
    ],
    keywords: "minimum format floor take anyway",
  },
  {
    id: "missing-track-backoff",
    topic: "hunting",
    question: "What happens when a hunt misses some or all tracks?",
    paragraphs: [
      "Any wanted track not covered by a release search is searched individually on a growing backoff schedule: 15 minutes, 1 hour, 3 hours, 12 hours, 24 hours, and then weekly.",
      "The release page shows each Discogs position, what is already on disk, and when the next search is scheduled. Click Search now on a track to skip the wait. After 3 misses, the release also appears in Needs you → No source for visibility while background retries continue.",
    ],
    links: [{ label: "Active hunts", to: { name: "hunts" } }],
    keywords: "missing tracks retry search backoff schedule search now",
  },

  // Downloads & retries
  {
    id: "download-failover-and-retries",
    topic: "downloads",
    question: "What happens if a download fails, stalls, or a peer goes offline?",
    paragraphs: [
      "If another ranked source above your quality floor holds the track, darksoulseek automatically fails over to it. When retries are needed, the track waits on a growing schedule: 30 minutes, 1 hour, 2 hours, then 4 hours (5 attempts in all).",
      "Wait timers are saved from the moment of failure, so quitting and reopening the app does not reset them. Open Handling to see every waiting track, its attempt count, and a Try now button to skip the wait.",
      "Once all 5 attempts are spent, the release shows in Needs you → Out of retries and the app searches once more. If that finds nothing on a release you are hunting, its normal search schedule takes over.",
    ],
    links: [
      { label: "Open Handling", to: { name: "handling" } },
      { label: "Open Transfers", to: { name: "transfers" } },
    ],
    keywords: "failover stalled offline peer handling retry schedule 5 attempts",
  },
  {
    id: "how-albums-are-filed",
    topic: "downloads",
    question: "Where do finished downloads go?",
    paragraphs: [
      "While a transfer is running, Soulseek writes to your Incomplete downloads folder, then moves finished transfers to your Downloads folder. Once darksoulseek verifies the file, it files the album into your Library folder under Artist - Album.",
      "If any configured folder is unreachable (such as an unmounted external drive or network share), automation pauses rather than marking your downloads as lost, and resumes once the folder is reachable again. The library has a small hidden file, .darksoulseek-library: as long as it is there, you can empty the folder and new albums are still filed. An empty library without it counts as an unplugged drive. Finished downloads wait meanwhile, in Needs you → Waiting to be filed.",
    ],
    links: [
      { label: "Folder settings", to: { name: "settings", query: { section: "folders" } } },
      { label: "Connections", to: { name: "settings", query: { section: "connections" } } },
    ],
    keywords: "filing folder artist album nas offline unmounted drive",
  },
  {
    id: "sharing",
    topic: "library",
    question: "Am I sharing anything on Soulseek?",
    paragraphs: [
      "Not unless you chose a folder. Settings → Folders → Shared folder is empty by default; with a folder there, other users can browse and download everything in it, subfolders included. Some users only let people who share download from them.",
      "Saving restarts the Soulseek engine so it scans the folder. Clear the field and save to stop. If you use your own slskd, or run darksoulseek on a server, sharing is set in slskd itself (SLSKD_SHARED_DIR or shares.directories).",
    ],
    links: [{ label: "Folder settings", to: { name: "settings", query: { section: "folders" } } }],
    keywords: "share shared upload leech peers privacy slskd",
  },

  // Needs you
  {
    id: "needs-you-lanes",
    topic: "needs-you",
    question: "Why is a release in Needs you, and what do its lists mean?",
    paragraphs: [
      "Needs you collects releases where automatic work deliberately stopped so you can make the call. The lists are ordered by urgency; the first 8 count toward the sidebar badge, while No source is informational only.",
    ],
    bullets: [
      "Errored: a finished download could not be written to the library in a way retrying cannot fix (for example, a folder permission or path error).",
      "Waiting to be filed: a download is finished, but the library folder is missing, its disk is full, or it is empty without its hidden file (.darksoulseek-library). Nothing is lost: the file is filed by itself once the folder is back or there is space. If you emptied the library on purpose, put any file in it, or turn on “Another app manages my albums” in Settings → Folders (if it is already on, turn it off and on again).",
      "Sources disagree: the highest-quality folder and the most complete folder are different uploads. Open Sources on the release page to take one folder or pick track by track.",
      "Incomplete tracklist: part of the album is already filed in your library while other wanted tracks are still missing and not downloading.",
      "Out of retries: all 5 download attempts were spent. Retry a track, or pick another source.",
      "Search stopped: a search was interrupted before finishing (for example, Soulseek disconnected mid-search). Hunt again once connected.",
      "Under your floor: only copies below your quality floor were found. Click Take anyway, or stop the hunt and start it again to look for a better copy.",
      "Unverified match: a peer's filename only loosely matches the Discogs track title (such as a remix or live note). The app never downloads fuzzy matches automatically.",
      "No source (not badged): searched 3+ times with nothing usable yet. Shows when it was last tried while slower background checks continue.",
    ],
    links: [{ label: "Open Needs you", to: { name: "needs-you" } }],
    keywords:
      "lanes badge errored waiting filed contested incomplete retries stopped floor unverified no source",
  },
  {
    id: "choose-between-sources",
    topic: "needs-you",
    question: "How do I choose when sources disagree?",
    paragraphs: [
      "When the best-sounding copy and the most complete copy come from different peers, open Sources on the release page. It lists each folder with a dot for every track it has, and the best picks are already circled.",
      "Click a dot to change a pick, then Download. To take files from one folder only, open that folder, tick the files you want and use its own Download button. Reset to best brings the first picks back.",
    ],
    links: [{ label: "Sources disagree", to: { name: "needs-you", params: { lane: "contested" } } }],
    keywords: "compare contested cherry pick partial mix sources pane",
  },

  // Auto
  {
    id: "how-auto-works",
    topic: "auto",
    question: "How does Auto work, and what does each switch control?",
    paragraphs: [
      "Auto runs the same hunt and download steps you can trigger by hand, split into two independent stages that both start off: Auto hunt searches unhunted releases in your scope, and Auto download queues the top verified source at or above your quality floor.",
      "Use the master switch on the Auto page to turn both stages on or off together, or toggle each stage individually (for example, hunt automatically while keeping downloads manual). Scope filters let you restrict Auto to specific genres, styles, decades, statuses, letters, or search text, and Include wantlist widens it beyond your Collection.",
    ],
    links: [
      { label: "Open Auto", to: { name: "auto" } },
      { label: "Hunting rules", to: { name: "settings", query: { section: "hunting" } } },
    ],
    keywords: "automation stages scope wantlist master switch unattended",
  },
  {
    id: "auto-window-and-pauses",
    topic: "auto",
    question: "Why is Auto paused, and how does the Schedule window work?",
    paragraphs: [
      "On the Auto page, the Window panel lets you pick which days of the week and which hours of the day Auto may start new work (including overnight windows like 22:00–06:00, or Full day).",
      "Auto pauses automatically rather than guessing whenever less than 50 GB is free, a configured folder cannot be read, or the library folder is empty without its hidden file (.darksoulseek-library). Releases that need a decision are skipped and left in Needs you. Your own clicks work when Auto is off or outside its window, but downloads still wait for disk space and readable folders.",
    ],
    links: [{ label: "Open Auto", to: { name: "auto" } }],
    keywords: "paused schedule window overnight disk full volume offline",
  },

  // Library & folders
  {
    id: "moving-library",
    topic: "library",
    question: "How do I move my library folder without breaking existing tracks?",
    paragraphs: [
      "Move or copy your album folders (keeping each Artist - Album folder intact) to the new drive or directory, then open Settings → Folders, set Library to that new root, and Save folders.",
      "Saving a changed Library path rewrites every filed album path under the previous root to the new one, and tells darksoulseek where future albums should land. It does not move files on disk — move them first, then save.",
    ],
    links: [{ label: "Folder settings", to: { name: "settings", query: { section: "folders" } } }],
    keywords: "move nas drive library root paths folders rewrite",
  },
  {
    id: "library-handoff",
    topic: "library",
    question: "Can I import my albums into Apple Music and delete them here?",
    paragraphs: [
      "Yes. Turn on “Another app manages my albums” in Settings → Folders. Once an album is filed, import it into the other app with a copy of its own, then delete the album folder from your Library folder. Keep the Library folder itself, and the hidden file .darksoulseek-library in it.",
      "The album still counts as in your library: it is not hunted or downloaded again, and Maintenance no longer lists its missing files. To get a track again, open its … menu on the release page and choose “Delete file from library”. Nothing is deleted if the file already left: the track is missing again and can be downloaded.",
    ],
    links: [{ label: "Folder settings", to: { name: "settings", query: { section: "folders" } } }],
    keywords: "itunes apple music import copy empty library delete albums another app missing files",
  },
  {
    id: "library-maintenance",
    topic: "library",
    question: "What is Library Maintenance?",
    paragraphs: [
      "Maintenance is one library scan, then tabs to work through findings: Names & tags, Broken files (tracks whose file is missing or cannot be read; missing ones are left out when another app manages your albums), Rescue missing, Untracked, Orphan folders (map a whole folder to Discogs), Extra in folder, Duplicates (pick a keeper and drop copies, or choose the track a shared file belongs to), and Bulk plan (optional retags, duplicate deletes, and clearing broken references, all from the saved report). Row and tab actions update the library right away; the page reloads your last completed scan when you return.",
      "Each finished scan saves maintenance-*.md and .json under the data folder. Bulk apply never rescans — it only runs what that report lists, and it looks at each copy again before deleting it: the better file must still be there, filed and playable. Clearing a broken reference checks the disk again too, so a drive that was away during the scan costs nothing. After apply, scan again when you want a fresh report. The hub Report cell opens .md / .json for the latest run; click the count for Settings → Scan reports.",
      "Deletes and renames are noted in the deletion log and the rename log (library-deletes.tsv and library-renames.tsv in the data folder). Open them from the Maintenance page; on desktop it shows where the file is. Bulk apply also notes deleted duplicates in the deletion log, and renaming one row is noted like renaming many. Release → Check files opens Maintenance for one album only.",
      "On a release page, each track row's … menu can permanently delete that copy from the library (file plus a delete-log row) or remove the row from the release; the release's own … menu has Delete library files for all of them. A file that another track uses stays, and only the track you chose is missing again. There is no undo. Manual search starts from either menu with the artist and track (or release) already in the fields.",
    ],
    links: [
      { label: "Maintenance", to: { name: "library-maintenance" } },
      { label: "Scan reports", to: { name: "settings", query: { section: "tools" } } },
    ],
    keywords:
      "maintenance audit duplicates retag rename dj rekordbox library batches scan report bulk plan orphan broken",
  },

  // Settings & recovery
  {
    id: "port-and-connections",
    topic: "settings",
    question: "Why does Port forwarding matter, and where do I check if everything is healthy?",
    paragraphs: [
      "Soulseek peers send search results and connect to you over your inbound TCP port (default 50300). If that port is closed on your router, searches return fewer results and some peers cannot transfer to you.",
      "Open Settings → Connections to check the engine, your inbound port from outside, and whether all three folders are readable.",
    ],
    links: [
      { label: "Connections", to: { name: "settings", query: { section: "connections" } } },
      { label: "Soulseek settings", to: { name: "settings", query: { section: "soulseek" } } },
    ],
    keywords: "port forwarding 50300 router firewall connections closed",
  },
  {
    id: "danger-zone-and-diagnostics",
    topic: "settings",
    question: "Something looks stuck — what do Danger zone and Diagnostics do?",
    paragraphs: [
      "Settings → Danger zone lets you clear the search queue, cancel all active downloads, or turn off both automatic stages in one step (each requires confirmation). Nothing already filed in your library is ever deleted, and cleared hunts keep the sources they already found.",
      "If something behaves unexpectedly, open Settings → Diagnostics to view live activity, run health checks, and save a diagnostics bundle you can attach to a bug report.",
    ],
    links: [
      { label: "Danger zone", to: { name: "settings", query: { section: "danger" } } },
      { label: "Diagnostics", to: { name: "settings", query: { section: "diagnostics" } } },
    ],
    keywords: "stuck clear queue cancel downloads stop automation diagnostics bug report",
  },
];
