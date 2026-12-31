import type { BulkWords } from "@/shared/bulk-outcome";
import { commands, confirmAction, type HealthRowDto } from "@/shared/ipc";

import { maintenanceRowIsName, maintenanceRowIsTag } from "./maintenance-display";
import {
  maintenanceFilesLabel,
  type MaintenanceRunState,
  runMaintenanceBatch,
  runMaintenanceEach,
} from "./maintenance-page-batch";
import { auditRowKey, missingRowKey, untrackedRowKey } from "./maintenance-row-settle";

const files = (done: string): BulkWords => ({ one: "file", many: "files", done });
const RENAME = { verb: "Renaming", words: files("renamed") };
const FILE = { verb: "Filing", words: files("filed") };
const WRITE_TAGS = { verb: "Writing tags to", words: files("retagged") };
const CLEAR = {
  verb: "Clearing references to",
  words: { one: "broken reference", many: "broken references", done: "cleared" },
};
const DELETE = { verb: "Deleting", words: files("deleted") };

type MissingRow = { release: number; position: string; path: string };

export const startRenameAllNames = async (args: {
  rows: HealthRowDto[];
  state: MaintenanceRunState;
  completeAuditRow: (row: HealthRowDto) => void;
}): Promise<void> => {
  const targets = args.rows.filter((row) => maintenanceRowIsName(row));
  if (targets.length === 0) {
    return;
  }
  const ok = await confirmAction(
    `Rename ${maintenanceFilesLabel(targets.length)} to their Discogs titles?\n\nEvery app holding the old paths — Rekordbox, playlists, cue sheets — stops resolving them. Each move is logged so they can be reconciled.`,
  );
  if (!ok) {
    return;
  }
  void runMaintenanceBatch(
    { ...RENAME, targets, settle: args.completeAuditRow, state: args.state },
    (batch) => commands.renameTracks(batch),
  );
};

export const startFileAllMissing = (args: {
  rows: MissingRow[];
  state: MaintenanceRunState;
  completeMissingRow: (row: { path: string }) => void;
}): void => {
  if (args.rows.length === 0) {
    return;
  }
  void runMaintenanceBatch(
    { ...FILE, targets: args.rows, settle: args.completeMissingRow, state: args.state },
    (batch) => commands.fileTracks(batch),
  );
};

/** A row that went through is unticked as it settles, so what was refused is what stays ticked. */
type Selected = {
  selected: ReadonlySet<string>;
  untick: (key: string) => void;
  state: MaintenanceRunState;
};

export const runSelectedNameActions = async (
  args: Selected & {
    kind: "rename" | "tag";
    rows: HealthRowDto[];
    completeAuditRow: (row: HealthRowDto) => void;
  },
): Promise<void> => {
  const targets = args.rows.filter((row) => {
    if (!args.selected.has(auditRowKey(row))) {
      return false;
    }
    return args.kind === "rename" ? maintenanceRowIsName(row) : maintenanceRowIsTag(row);
  });
  if (targets.length === 0) {
    return;
  }
  const settle = (row: HealthRowDto) => {
    args.untick(auditRowKey(row));
    args.completeAuditRow(row);
  };
  if (args.kind === "tag") {
    void runMaintenanceEach({ ...WRITE_TAGS, targets, settle, state: args.state }, (row) =>
      commands.writeTrackTags(row.release, row.position),
    );
    return;
  }
  const ok = await confirmAction(
    `Rename ${maintenanceFilesLabel(targets.length)} to their Discogs titles?\n\nEach rename is noted in the rename log.`,
  );
  if (ok) {
    void runMaintenanceBatch({ ...RENAME, targets, settle, state: args.state }, (batch) =>
      commands.renameTracks(batch),
    );
  }
};

export const runSelectedBrokenActions = (
  args: Selected & { rows: HealthRowDto[]; completeAuditRow: (row: HealthRowDto) => void },
): void => {
  const targets = args.rows.filter((row) => args.selected.has(auditRowKey(row)));
  if (targets.length === 0) {
    return;
  }
  const settle = (row: HealthRowDto) => {
    args.untick(auditRowKey(row));
    args.completeAuditRow(row);
  };
  void runMaintenanceEach({ ...CLEAR, targets, settle, state: args.state }, (row) =>
    commands.clearStaleFiled(row.release, row.position),
  );
};

export const runSelectedMissingActions = (
  args: Selected & { rows: MissingRow[]; completeMissingRow: (row: { path: string }) => void },
): void => {
  const targets = args.rows.filter((row) => args.selected.has(missingRowKey(row.path)));
  if (targets.length === 0) {
    return;
  }
  const settle = (row: MissingRow) => {
    args.untick(missingRowKey(row.path));
    args.completeMissingRow(row);
  };
  void runMaintenanceBatch({ ...FILE, targets, settle, state: args.state }, (batch) =>
    commands.fileTracks(batch),
  );
};

/** Deletes files no track points at, after the user confirmed which. */
export const deleteUntrackedFiles = (args: {
  paths: readonly string[];
  untick: (key: string) => void;
  state: MaintenanceRunState;
  completeUntrackedRow: (path: string) => void;
}): void => {
  const settle = ({ path }: { path: string }) => {
    args.untick(untrackedRowKey(path));
    args.completeUntrackedRow(path);
  };
  void runMaintenanceEach(
    { ...DELETE, targets: args.paths.map((path) => ({ path })), settle, state: args.state },
    (row) => commands.deleteUntracked(row.path),
  );
};

export const runSelectedUntrackedActions = async (
  args: Selected & { rows: { path: string }[]; completeUntrackedRow: (path: string) => void },
): Promise<void> => {
  const paths = args.rows.map((row) => row.path).filter((path) => args.selected.has(untrackedRowKey(path)));
  if (
    paths.length === 0 ||
    !(await confirmAction(
      `Delete ${String(paths.length)} untracked file(s)?\n\nEach deletion is noted in the deletion log.`,
    ))
  ) {
    return;
  }
  deleteUntrackedFiles({ ...args, paths });
};
