import { computed, ref, type ComputedRef } from "vue";

import type { HealthDto, HealthRowDto } from "@/shared/ipc";

import {
  ROW_SETTLE_MS,
  auditRowKey,
  missingRowKey,
  untrackedRowKey,
  type DupeGroup,
} from "./maintenance-row-settle";

/**
 * Rows that have just been fixed: the short settle animation, and the lane rows the audit hides once a file is
 * filed or deleted. The composable owns the actions; this owns the bookkeeping they share.
 */
export const createMaintenanceRows = (view: ComputedRef<HealthDto | undefined>) => {
  const settled = ref<Record<string, number>>({});
  const fixed = ref<string[]>([]);
  const filed = ref<string[]>([]);
  const deleted = ref<string[]>([]);
  const confirming = ref<ReadonlySet<string>>(new Set());

  /** Rows of the scan on screen still settling: a new scan must not lose a finding to an older one's timer. */
  const timers = new Set<number>();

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

  const completeDupeGroup = (group: DupeGroup) => {
    settleRow(group.key, () => undefined);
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

  const reset = () => {
    for (const timer of timers) {
      window.clearTimeout(timer);
    }
    timers.clear();
    settled.value = {};
    fixed.value = [];
    filed.value = [];
    deleted.value = [];
    confirming.value = new Set();
  };

  return {
    settled,
    fixed,
    filed,
    deleted,
    auditRows,
    brokenRows,
    rows,
    missingOnDisk,
    untracked,
    settleRow,
    isRowSettling,
    completeAuditRow,
    completeMissingRow,
    completeUntrackedRow,
    completeDupeGroup,
    reset,
  };
};
