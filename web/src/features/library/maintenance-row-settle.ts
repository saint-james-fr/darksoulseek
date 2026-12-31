import type { DuplicateCopyDto, DuplicateDto, HealthRowDto, SharedFileDto } from "@/shared/ipc";

export const ROW_SETTLE_MS = import.meta.env.MODE === "test" ? 0 : 2_200;

export const auditRowKey = (row: HealthRowDto): string =>
  `${String(row.release)}:${row.position}:${row.class}`;

export const missingRowKey = (path: string): string => `missing:${path}`;

export const untrackedRowKey = (path: string): string => `untracked:${path}`;

export const extraRowKey = (folder: string): string => `extra:${folder}`;

export const orphanRowKey = (folder: string): string => `orphan:${folder}`;

/** A group on screen: the copies still there, under the key the scan gave it. */
export type DupeGroup = DuplicateDto & { key: string; copyPaths: DuplicateCopyDto[] };

/** One file that several tracks are filed on. */
export type SharedFile = SharedFileDto & { key: string };

export const sharedRowKey = (path: string): string => `shared:${path}`;

export const copiesLabel = ({ copyPaths, creditedVariant }: DupeGroup): string =>
  `${String(copyPaths.length)} ${copyPaths.length === 1 ? "copy" : "copies"}${creditedVariant ? " · matched by name" : ""}`;

/**
 * Names a group by its files as scanned: a release can hold several groups with one title ("Untitled"), and a keeper
 * or an open pane must never pass from one to the other.
 */
export const dupeGroupRowKey = (scanned: DuplicateDto): string =>
  `dupe:${JSON.stringify((scanned.copyPaths ?? []).map((copy) => copy.path))}`;
