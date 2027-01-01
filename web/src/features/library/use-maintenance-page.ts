import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed, onMounted, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";

import { libraryReportsQuery, settingsQuery } from "@/app/queries";
import { failureToast } from "@/shared/failure-toast";
import {
  commands,
  confirmAction,
  type AppliedTrackDto,
  type HealthDto,
  type HealthRowDto,
  type MaintenanceAppliedDto,
  type MaintenanceDto,
  type ReportFileDto,
} from "@/shared/ipc";
import { notify } from "@/shared/notify";
import type { SummaryCell } from "@/shared/ui/summary-cell";
import { useSelection } from "@/shared/ui/use-selection";

import {
  maintenanceRowIsName,
  maintenanceRowIsTag,
  pathFileName,
  pathInLibrary,
} from "./maintenance-display";
import {
  defaultMaintenanceLane,
  maintenanceLaneQuery,
  maintenanceTabItems,
  queryForMaintenanceLane,
  type MaintenanceLane,
  type MaintenanceTabItem,
} from "./maintenance-lanes";
import {
  maintenanceOp,
  maintenanceOpDetail,
  maintenanceOpLabel,
  markMaintenanceOpRunning,
  resetMaintenanceOp,
  stopMaintenanceOp,
} from "./maintenance-op-store";
import { openLibraryPathLog, openMaintenanceReportFile } from "./maintenance-page-open";
import { releaseFromRoute } from "./maintenance-page-route";
import {
  deleteUntrackedFiles,
  runSelectedBrokenActions,
  runSelectedMissingActions,
  runSelectedNameActions,
  runSelectedUntrackedActions,
  startFileAllMissing,
  startRenameAllNames,
} from "./maintenance-page-selected-actions";
import { selectableKeysForLane } from "./maintenance-page-selection";
import { useMaintenanceRowCommands } from "./maintenance-row-commands";
import { createMaintenanceRows } from "./maintenance-row-progress";
import { adjustSummaryForSettled, buildMaintenanceSummaryCells } from "./maintenance-page-summary";
import { auditRowKey } from "./maintenance-row-settle";
import { maintenanceSession } from "./maintenance-session";
import { useMaintenanceApply } from "./use-maintenance-apply";

export const useMaintenancePage = () => {
  const route = useRoute();
  const router = useRouter();
  const queryClient = useQueryClient();
  const session = maintenanceSession(queryClient);
  const scope = ref<number | null>(releaseFromRoute(route.query));

  /** A stopped scan hands back the session before it, so the data alone cannot tell the two apart. */
  let scanStopped = false;

  const maintenance = useQuery({
    queryKey: computed(() => ["library-maintenance", scope.value] as const),
    queryFn: async () => {
      const key = ["library-maintenance", scope.value] as const;
      const previous = queryClient.getQueryData<MaintenanceDto>(key);
      const next = await commands.libraryMaintenance(scope.value);
      scanStopped = next.canceled;
      if (next.canceled && previous !== undefined) {
        return previous;
      }
      return next;
    },
    enabled: false,
  });

  const scanResult = computed((): MaintenanceDto | undefined => maintenance.data.value);

  const view = computed((): HealthDto | undefined => {
    const data = maintenance.data.value;
    if (data === undefined || data.canceled) {
      return undefined;
    }
    return data.health;
  });

  /** Files another app took over: expected to be gone, so they are in no list. */
  const handedOver = computed(() => scanResult.value?.handedOver ?? 0);

  const reports = useQuery(libraryReportsQuery);

  const settings = useQuery(settingsQuery);

  const libraryHandoff = computed(() => settings.data.value?.libraryHandoff ?? false);

  const libraryRoot = computed(() => settings.data.value?.folders?.library);

  const maintenanceReports = computed((): ReportFileDto[] =>
    (reports.data.value ?? []).filter((report) => report.kind === "maintenance"),
  );

  /** A scan or an apply takes minutes. When it ends behind another page, its toast leads back here. */
  const wayBack = () =>
    router.currentRoute.value.name === "library-maintenance"
      ? undefined
      : {
          label: "Open Maintenance",
          run: () => {
            void router.push({ name: "library-maintenance" });
          },
        };

  const startScan = () => {
    const key = "maintenance-scan";
    notify.dismiss(key);
    markMaintenanceOpRunning("scan");
    void maintenance.refetch().then((scan) => {
      // On this page the results, or the reason there are none, are what the user sees.
      const action = wayBack();
      if (action !== undefined) {
        if (scan.error) {
          notify.failure("The library scan could not run", scan.error, { key, action });
        } else if (!scanStopped) {
          notify.success("Library scan finished", { key, action });
        }
      }
      // Unit tests and quiet cancels never get a progress event — clear a stuck "running" overlay.
      if (maintenanceOp.current?.op === "scan" && maintenanceOp.current.status === "running") {
        resetMaintenanceOp();
      }
    });
  };

  const refresh = () => {
    startScan();
  };

  const scanAll = () => {
    scope.value = null;
    const lane = maintenanceLaneQuery(route.query) ?? "names";
    void router.replace({ name: "library-maintenance", query: queryForMaintenanceLane(lane, null) });
    startScan();
  };

  const hydrateFromDisk = async () => {
    if (scope.value !== null) {
      return;
    }
    if (maintenance.data.value !== undefined) {
      return;
    }
    if (maintenanceReports.value.length === 0) {
      return;
    }
    try {
      const data = await commands.loadLibraryMaintenance(null);
      queryClient.setQueryData(["library-maintenance", null], data);
    } catch {
      // Only release-scoped reports (or nothing loadable) — hub stays empty until a full scan.
    }
  };

  watch(
    maintenanceReports,
    () => {
      void hydrateFromDisk();
    },
    { immediate: true },
  );

  onMounted(() => {
    if (scope.value !== null) {
      startScan();
    }
  });

  const {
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
    reset: resetRows,
  } = createMaintenanceRows(view, session.rows);

  /** The missing tracks the scan found this file for. */
  const missingAt = (path: string) => (view.value?.missingOnDisk ?? []).filter((row) => row.path === path);

  const summary = computed(() => {
    const base = view.value?.summary;
    if (base === undefined) {
      return undefined;
    }
    return adjustSummaryForSettled(base, settled.value);
  });

  const fixedSinceScan = computed(() => fixed.value.length + filed.value.length + deleted.value.length);
  const issueCount = computed(
    () => rows.value.length + brokenRows.value.length + missingOnDisk.value.length + untracked.value.length,
  );
  const bulkStaleClears = computed(
    () => (summary.value?.missingFile ?? 0) + (summary.value?.unreadable ?? 0),
  );
  const laneCounts = computed((): Record<MaintenanceLane, number> => ({
    names: rows.value.length,
    broken: brokenRows.value.length,
    missing: missingOnDisk.value.length,
    untracked: untracked.value.length,
    orphans: orphanFolders.value.length,
    extra: view.value?.extraCopies.length ?? 0,
    dupes: sharedFiles.value.length + duplicateGroups.value.length,
    plan: (scanResult.value?.tagChanges ?? 0) + (scanResult.value?.deletions ?? 0) + bulkStaleClears.value,
  }));

  const tabItems = computed((): MaintenanceTabItem[] => maintenanceTabItems(laneCounts.value, scope.value));

  const defaultLane = (): MaintenanceLane => defaultMaintenanceLane(tabItems.value);

  const resolvedLane = computed((): MaintenanceLane | null => {
    if (view.value === undefined) {
      return null;
    }
    const named = maintenanceLaneQuery(route.query);
    if (named !== undefined) {
      return named;
    }
    return defaultLane();
  });

  watch(
    resolvedLane,
    (lane) => {
      if (lane === null || lane === maintenanceLaneQuery(route.query)) {
        return;
      }
      void router.replace({
        name: "library-maintenance",
        query: queryForMaintenanceLane(lane, scope.value),
      });
    },
    { immediate: true },
  );

  const openMaintenanceReport = async (format: "md" | "json") => {
    const session = scanResult.value;
    if (session?.reportPath && session.jsonPath) {
      await openMaintenanceReportFile(format, session);
      return;
    }
    const latest = maintenanceReports.value[0];
    if (latest === undefined) {
      return;
    }
    await openMaintenanceReportFile(format, {
      reportPath: latest.markdown,
      jsonPath: latest.json,
    });
  };

  const summaryCells = computed((): SummaryCell[] => {
    const value = summary.value;
    if (value === undefined) {
      return [];
    }
    return buildMaintenanceSummaryCells({
      summary: value,
      issueCount: issueCount.value,
      planCount: laneCounts.value.plan,
      scope: scope.value,
      reportCount: maintenanceReports.value.length,
      openReport: (format) => {
        void openMaintenanceReport(format);
      },
    });
  });

  const { rename, tag, clearStale, fileIt, remove } = useMaintenanceRowCommands({
    completeAuditRow,
    completeMissingRow,
    completeUntrackedRow,
  });
  /** The row whose own button is at work. A position alone names a track of every release. */
  const isRowBusy = (row: HealthRowDto) =>
    [rename, tag, clearStale].some(
      ({ isPending, variables }) =>
        isPending.value && variables.value !== undefined && auditRowKey(variables.value) === auditRowKey(row),
    );
  const nameCount = computed(() => rows.value.filter((row) => maintenanceRowIsName(row)).length);
  const filingPath = computed(() => (fileIt.isPending.value ? fileIt.variables.value?.path : undefined));

  const runState = session.run;

  const startRename = () => {
    void startRenameAllNames({
      rows: rows.value,
      state: runState,
      completeAuditRow,
    });
  };

  const startFileAll = () => {
    startFileAllMissing({
      rows: missingOnDisk.value,
      state: runState,
      completeMissingRow,
    });
  };

  const stop = () => {
    runState.stopRequested.value = true;
  };

  const folderOf = (release: number) => {
    const folder = view.value?.extraCopies.find((row) => row.release === release)?.folder;
    return folder === undefined ? "this release" : pathFileName(folder);
  };
  const tracklistRefusal = (action: "check" | "refresh") =>
    failureToast((release: number) => ({
      key: `maintenance-tracklist-${action}:${String(release)}`,
      title: `Could not ${action} the tracklist of ${folderOf(release)}`,
    }));
  const check = useMutation({
    mutationFn: (release: number) => commands.checkTracklist(release),
    ...tracklistRefusal("check"),
  });
  /** What the last check said, on the row it was asked for. */
  const checkOf = (release: number) => {
    const found = check.data.value;
    if (found === undefined || check.variables.value !== release) {
      return undefined;
    }
    const differences = [
      found.positionsMatch ? null : "positions differ",
      found.titlesMatch ? null : "titles differ",
    ].filter((part) => part !== null);
    const counts = `Store ${String(found.stored)} · Discogs ${String(found.discogs)}`;
    return { text: [counts, ...differences].join(" · "), differs: differences.length > 0 };
  };
  const refreshTracklist = useMutation({
    mutationFn: (release: number) => commands.refreshTracklist(release),
    ...tracklistRefusal("refresh"),
    onSuccess: () => {
      notify.success("Tracklist refreshed", {
        key: "maintenance-tracklist",
        description: "Files followed their titles to the new positions.",
      });
      refresh();
    },
  });

  const scanStopping = ref(false);
  watch(
    () => maintenance.isFetching.value,
    (pending) => {
      if (!pending) {
        scanStopping.value = false;
        if (maintenance.data.value !== undefined) {
          void reports.refetch();
        }
      }
    },
  );

  const stopScan = () => {
    void stopMaintenanceOp("scan", scanStopping);
  };

  const scanProgress = computed(() => (maintenanceOp.current?.op === "scan" ? maintenanceOp.current : null));
  const scanProgressLabel = computed(() =>
    scanProgress.value !== null
      ? maintenanceOpLabel.value
      : view.value
        ? "Scanning again"
        : "Scanning the library",
  );
  const scanProgressDetail = computed(() =>
    scanProgress.value !== null ? maintenanceOpDetail.value : "Tags, folders, and bulk plan",
  );

  /** Takes exactly what the apply names off the lists. A file that failed keeps its row, so it can be tried again. */
  const settleApplied = (did: MaintenanceAppliedDto) => {
    queryClient.setQueryData<MaintenanceDto>(
      ["library-maintenance", scope.value],
      (current) => current && { ...current, tagChanges: did.tagChangesLeft, deletions: did.deletionsLeft },
    );
    const names = (tracks: AppliedTrackDto[]) => {
      const keys = new Set(tracks.map((track) => `${String(track.release)}:${track.position}`));
      return (row: HealthRowDto) => keys.has(`${String(row.release)}:${row.position}`);
    };
    const wasTagged = names(did.tagged);
    const wasCleared = names(did.cleared);
    rows.value.filter((row) => maintenanceRowIsTag(row) && wasTagged(row)).forEach(completeAuditRow);
    brokenRows.value.filter(wasCleared).forEach(completeAuditRow);
    const gone = new Set(did.deleted);
    for (const { path } of untracked.value.filter((file) => gone.has(file.path))) {
      completeUntrackedRow(path);
    }
  };

  const plan = useMaintenanceApply({
    scanResult,
    staleClears: bulkStaleClears,
    settle: settleApplied,
    wayBack,
  });

  /** Deletes files no track points at, once the user confirmed which. */
  const deleteFiles = (paths: readonly string[]) => {
    deleteUntrackedFiles({ paths, state: runState, completeUntrackedRow });
  };

  const displayPath = (path: string) => pathInLibrary(path, libraryRoot.value);

  const confirmDelete = async (path: string) => {
    if (await confirmAction(`Delete this file from the library?\n\n${displayPath(path)}`)) {
      remove.mutate(path);
    }
  };

  // A fixed row is on its way out: it leaves the selection as it settles, so what was refused is what stays ticked.
  const selection = useSelection(
    () =>
      selectableKeysForLane({
        lane: resolvedLane.value,
        nameRows: rows.value,
        brokenRows: brokenRows.value,
        missingPaths: missingOnDisk.value,
        untrackedPaths: untracked.value,
      }).filter((key) => !isRowSettling(key)),
    () => resolvedLane.value,
  );

  const thumbUrlFor = (release: number): string | null => {
    const entry = view.value?.thumbs?.find((thumb) => thumb.release === release);
    return entry?.thumbUrl ?? null;
  };

  const openPathLog = async (kind: "deletes" | "renames") => {
    const path = kind === "deletes" ? view.value?.deleteLogPath : view.value?.renameLogPath;
    await openLibraryPathLog(kind, path);
  };

  const runSelectedNames = (kind: "rename" | "tag") => {
    void runSelectedNameActions({
      kind,
      isSelected: selection.has,
      rows: rows.value,
      state: runState,
      completeAuditRow,
    });
  };

  const runSelectedBroken = () => {
    runSelectedBrokenActions({
      isSelected: selection.has,
      rows: brokenRows.value,
      state: runState,
      completeAuditRow,
    });
  };

  const runSelectedMissing = () => {
    runSelectedMissingActions({
      isSelected: selection.has,
      rows: missingOnDisk.value,
      state: runState,
      completeMissingRow,
    });
  };

  const runSelectedUntracked = () => {
    void runSelectedUntrackedActions({
      isSelected: selection.has,
      rows: untracked.value,
      state: runState,
      completeUntrackedRow,
    });
  };

  const reset = () => {
    resetRows();
    scanStopping.value = false;
    plan.reset();
    for (const command of [rename, tag, clearStale, fileIt, remove]) {
      command.reset();
    }
  };

  // What was fixed belongs to one scan. A run goes on across a new one: what it changes is changed for both.
  watch(
    () =>
      scanResult.value &&
      `${scope.value === null ? "hub" : String(scope.value)}:${scanResult.value.jsonPath}`,
    (scan) => {
      if (scan !== undefined && scan !== session.scan) {
        session.scan = scan;
        reset();
      }
    },
    { immediate: true },
  );

  return {
    maintenance,
    scope,
    view,
    scanResult,
    refresh,
    scanAll,
    scanProgress,
    scanProgressLabel,
    scanProgressDetail,
    scanStopping,
    stopScan,
    summaryCells,
    fixedSinceScan,
    handedOver,
    libraryHandoff,
    resolvedLane,
    tabItems,
    rows,
    brokenRows,
    missingOnDisk,
    untracked,
    duplicateGroups,
    sharedFiles,
    orphanFolders,
    nameCount,
    missingAt,
    isRowSettling,
    isRowBusy,
    completeCopy,
    completeDupeGroup,
    completeShared,
    completeOrphan,
    progress: runState.progress,
    running: runState.running,
    stop,
    startRename,
    startFileAll,
    rename,
    tag,
    clearStale,
    fileIt,
    filingPath,
    remove,
    confirmDelete,
    deleteFiles,
    check,
    checkOf,
    refreshTracklist,
    plan,
    openMaintenanceReport,
    openPathLog,
    displayPath,
    thumbUrlFor,
    selection,
    runSelectedNames,
    runSelectedBroken,
    runSelectedMissing,
    runSelectedUntracked,
  };
};

export type MaintenancePageContext = ReturnType<typeof useMaintenancePage>;
