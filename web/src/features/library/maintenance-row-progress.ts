import { computed, ref, type ComputedRef } from "vue";

import type { HealthDto, HealthRowDto } from "@/shared/ipc";

import {
  ROW_SETTLE_MS,
  auditRowKey,
  dupeGroupRowKey,
  missingRowKey,
  orphanRowKey,
  sharedRowKey,
  untrackedRowKey,
  type DupeGroup,
  type SharedFile,
} from "./maintenance-row-settle";

/** What was fixed since the scan on screen, and the rows still showing it. */
export const freshRowState = () => ({
  settled: ref<Record<string, number>>({}),
  fixed: ref<string[]>([]),
  filed: ref<string[]>([]),
  deleted: ref<string[]>([]),
  droppedCopies: ref<string[]>([]),
  adoptedFolders: ref<string[]>([]),
  /** Shared files the user gave to one track, by row key. */
  given: ref<string[]>([]),
  confirming: ref<ReadonlySet<string>>(new Set()),
  /** Rows of the scan on screen still settling: a new scan must not lose a finding to an older one's timer. */
  timers: new Set<number>(),
});

/**
 * Rows that have just been fixed: the short settle animation, and the lane rows the audit hides once a file is
 * filed or deleted. The composable owns the actions; this owns the bookkeeping they share.
 */
export const createMaintenanceRows = (view: ComputedRef<HealthDto | undefined>, state = freshRowState()) => {
  const { settled, fixed, filed, deleted, droppedCopies, adoptedFolders, given, confirming, timers } = state;

  const settleRow = (key: string, remove: () => void) => {
    confirming.value = new Set([...confirming.value, key]);
    const timer = window.setTimeout(() => {
      timers.delete(timer);
      const next = new Set(confirming.value);
      next.delete(key);
      confirming.value = next;
      remove();
    }, ROW_SETTLE_MS);
    timers.add(timer);
  };

  const isRowSettling = (key: string): boolean => confirming.value.has(key);

  const markFixed = (row: HealthRowDto) => {
    fixed.value = [...fixed.value, auditRowKey(row)];
    settled.value = { ...settled.value, [row.class]: (settled.value[row.class] ?? 0) + 1 };
  };

  const completeAuditRow = (row: HealthRowDto) => {
    settleRow(auditRowKey(row), () => {
      markFixed(row);
    });
  };

  const completeMissingRow = (row: { path: string }) => {
    settleRow(missingRowKey(row.path), () => {
      filed.value = [...filed.value, row.path];
    });
  };

  const completeUntrackedRow = (path: string) => {
    settleRow(untrackedRowKey(path), () => {
      deleted.value = [...deleted.value, path];
    });
  };

  const completeCopy = (path: string) => {
    droppedCopies.value = [...droppedCopies.value, path];
  };

  const completeDupeGroup = (group: DupeGroup) => {
    settleRow(group.key, () => undefined);
  };

  const completeShared = ({ key }: SharedFile) => {
    settleRow(key, () => {
      given.value = [...given.value, key];
    });
  };

  const completeOrphan = (folder: string) => {
    settleRow(orphanRowKey(folder), () => {
      adoptedFolders.value = [...adoptedFolders.value, folder];
    });
  };

  const auditRows = computed(() =>
    (view.value?.rows ?? []).filter((row) => !fixed.value.includes(auditRowKey(row))),
  );
  const brokenRows = computed(() =>
    auditRows.value.filter((row) => row.class === "missing_file" || row.class === "unreadable"),
  );
  const nameLaneClasses = new Set(["name_wrong", "tag_wrong", "no_title_tag", "title_wrong", "disagree"]);
  const rows = computed(() => auditRows.value.filter((row) => nameLaneClasses.has(row.class)));
  const missingOnDisk = computed(() =>
    (view.value?.missingOnDisk ?? []).filter((row) => !filed.value.includes(row.path)),
  );
  const untracked = computed(() =>
    (view.value?.untracked ?? []).filter((row) => !deleted.value.includes(row.path)),
  );
  const duplicateGroups = computed((): DupeGroup[] =>
    (view.value?.duplicates ?? [])
      .map((group) => ({
        ...group,
        key: dupeGroupRowKey(group),
        copyPaths: (group.copyPaths ?? []).filter((copy) => !droppedCopies.value.includes(copy.path)),
      }))
      // With one copy left there is nothing to choose, but the row stays while it says so.
      .filter((group) => group.copyPaths.length > 1 || isRowSettling(group.key)),
  );
  const sharedFiles = computed((): SharedFile[] =>
    (view.value?.shared ?? [])
      .map((file) => ({ ...file, key: sharedRowKey(file.path) }))
      .filter((file) => !given.value.includes(file.key)),
  );
  const orphanFolders = computed(() =>
    (view.value?.orphanFolders ?? []).filter((folder) => !adoptedFolders.value.includes(folder.folder)),
  );

  const reset = () => {
    for (const timer of timers) {
      window.clearTimeout(timer);
    }
    timers.clear();
    settled.value = {};
    fixed.value = [];
    filed.value = [];
    deleted.value = [];
    droppedCopies.value = [];
    adoptedFolders.value = [];
    given.value = [];
    confirming.value = new Set();
  };

  return {
    settled,
    fixed,
    filed,
    deleted,
    brokenRows,
    rows,
    missingOnDisk,
    untracked,
    duplicateGroups,
    sharedFiles,
    orphanFolders,
    isRowSettling,
    completeAuditRow,
    completeMissingRow,
    completeUntrackedRow,
    completeCopy,
    completeDupeGroup,
    completeShared,
    completeOrphan,
    reset,
  };
};
