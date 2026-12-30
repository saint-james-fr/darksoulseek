import { useMutation, useQuery, useQueryClient } from "@tanstack/vue-query";
import { computed, onMounted, ref, watch, type Ref } from "vue";
import { useRoute, useRouter } from "vue-router";

import {
  commands,
  errorMessage,
  type DuplicateCopyDto,
  type DuplicateDto,
  type HealthDto,
  type HealthRowDto,
  type MaintenanceApplyOptions,
  type MaintenanceDto,
  type MatchDto,
  type ReportFileDto,
  type ScopeDto,
} from "@/shared/ipc";
import { failureToast } from "@/shared/failure-toast";
import { notify } from "@/shared/notify";
import {
  maintenanceOp,
  maintenanceOpDetail,
  maintenanceOpLabel,
  maintenanceOpRunning,
  markMaintenanceOpRunning,
  resetMaintenanceOp,
} from "./maintenance-op-store";
import type { SummaryCell } from "@/shared/ui/summary-cell";
import {
  maintenanceClassLabel,
  maintenanceClassTone,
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
  canApplyMaintenanceSelection,
  MAINTENANCE_APPLY_TOAST,
  maintenanceApplyLabel,
  reportMaintenanceApply,
} from "./maintenance-page-apply";
import { maintenanceFilesLabel, type MaintenanceRunState } from "./maintenance-page-batch";
import { openLibraryPathLog, openMaintenanceReportFile } from "./maintenance-page-open";
import {
  createOrphanInspector,
  withOrphanDiscogs,
  withOrphanScope,
  withOrphanTitle,
  type OrphanInspectorState,
} from "./maintenance-page-orphans";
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
import { createSelectionState, dupeGroupKey } from "./maintenance-page-selection";
import { createMaintenanceRows } from "./maintenance-row-progress";
import { adjustSummaryForSettled, buildMaintenanceSummaryCells } from "./maintenance-page-summary";
import {
  ROW_SETTLE_MS,
  auditRowKey,
  dupeGroupRowKey,
  missingRowKey,
  orphanRowKey,
  untrackedRowKey,
} from "./maintenance-row-settle";
import { bindMaintenanceSessionIdentity } from "./maintenance-session-identity";

export const useMaintenancePage = () => {
  const route = useRoute();
  const router = useRouter();
  const queryClient = useQueryClient();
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

  const reports = useQuery({
    queryKey: ["library-reports"] as const,
    queryFn: () => commands.listLibraryReports(),
  });

  const settings = useQuery({
    queryKey: ["settings"] as const,
    queryFn: () => commands.getSettings(),
  });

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
    settleRow,
    isRowSettling,
    completeAuditRow,
    completeMissingRow,
    completeUntrackedRow,
    completeDupeGroup,
    reset: resetRows,
  } = createMaintenanceRows(view);

  const droppedDupes = ref<string[]>([]);
  const dupeKeepers = ref<Record<string, string>>({});
  const duplicateGroups = computed(() =>
    (view.value?.duplicates ?? [])
      .map((group) => ({
        ...group,
        copyPaths: (group.copyPaths ?? []).filter((copy) => !droppedDupes.value.includes(copy.path)),
      }))
      .filter((group) => group.copyPaths.length > 1),
  );
  const missingByPath = computed(() => {
    const map = new Map<string, { release: number; position: string; path: string; title: string }>();
    for (const row of view.value?.missingOnDisk ?? []) {
      map.set(row.path, row);
    }
    return map;
  });
  const missingForPath = (path: string) => missingByPath.value.get(path);
  const dupeKey = dupeGroupKey;
  const dupeKeeper = (group: DuplicateDto) => dupeKeepers.value[dupeKey(group)];
  const pickDupeKeeper = (group: DuplicateDto, copy: DuplicateCopyDto) => {
    dupeKeepers.value = { ...dupeKeepers.value, [dupeKey(group)]: copy.path };
  };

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
  const resolvedOrphans = ref<string[]>([]);
  const orphanFolders = computed(() =>
    (view.value?.orphanFolders ?? []).filter((folder) => !resolvedOrphans.value.includes(folder.folder)),
  );

  const laneCounts = computed((): Record<MaintenanceLane, number> => ({
    names: rows.value.length,
    broken: brokenRows.value.length,
    missing: missingOnDisk.value.length,
    untracked: untracked.value.length,
    orphans: orphanFolders.value.length,
    extra: view.value?.extraCopies.length ?? 0,
    dupes: duplicateGroups.value.length,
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

  /** One toast per file and verb. What went through is the row's own "Done", so only a refusal is raised. */
  const fileRefusal = <Row extends { path: string }>(action: string, describe: (file: string) => string) =>
    failureToast((row: Row) => ({
      key: `maintenance-${action}:${row.path}`,
      title: `Could not ${describe(pathFileName(row.path))}`,
    }));

  const rename = useMutation({
    mutationFn: (row: HealthRowDto) => commands.renameTrack(row.release, row.position),
    ...fileRefusal<HealthRowDto>("rename", (file) => `rename ${file}`),
    onSuccess: (_path, row) => {
      completeAuditRow(row);
    },
  });
  const tag = useMutation({
    mutationFn: (row: HealthRowDto) => commands.writeTrackTags(row.release, row.position),
    ...fileRefusal<HealthRowDto>("tag", (file) => `write the tags of ${file}`),
    onSuccess: (_result, row) => {
      completeAuditRow(row);
    },
  });
  const clearRefusal = fileRefusal<HealthRowDto>("clear", (file) => `clear the reference to ${file}`);
  const clearStale = useMutation({
    mutationFn: (row: HealthRowDto) => commands.clearStaleFiled(row.release, row.position),
    onMutate: clearRefusal.onMutate,
    onSuccess: (_result, row) => {
      completeAuditRow(row);
    },
    onError: (error, row, said) => {
      const text = errorMessage(error);
      // The reference is already gone, which is what was asked for.
      if (
        text.includes("not filed") ||
        text.includes("no track at position") ||
        text.includes("Unknown track")
      ) {
        completeAuditRow(row);
        return;
      }
      clearRefusal.onError(error, row, said);
    },
  });
  const droppingDupes = ref(false);
  const dropOtherDuplicateCopies = async (group: DuplicateDto) => {
    const keeper = dupeKeeper(group);
    if (keeper === undefined) {
      return;
    }
    const drops = (group.copyPaths ?? []).filter((copy) => copy.path !== keeper);
    if (drops.length === 0) {
      return;
    }
    const preview = drops.map((copy) => displayPath(copy.path)).join("\n");
    if (
      !window.confirm(
        `Drop ${maintenanceFilesLabel(drops.length)} and keep one?\n\nKeep: ${displayPath(keeper)}\n\n${preview}`,
      )
    ) {
      return;
    }
    const key = `maintenance-dupes:${dupeKey(group)}`;
    notify.dismiss(key);
    droppingDupes.value = true;
    try {
      for (const copy of drops) {
        await commands.dropDuplicateCopy(group.release, keeper, copy.path);
        droppedDupes.value = [...droppedDupes.value, copy.path];
      }
      closeDupeInspector();
      completeDupeGroup(group);
      notify.success(`Dropped ${String(drops.length)} ${drops.length === 1 ? "copy" : "copies"}`, {
        key,
        description: `Kept ${displayPath(keeper)}`,
      });
    } catch (failure) {
      notify.failure(`Could not drop every other copy of ${group.title}`, failure, { key });
    } finally {
      droppingDupes.value = false;
    }
  };
  type MissingRow = { release: number; position: string; path: string; title: string };
  const linkRefusal = fileRefusal<MissingRow>("link", (file) => `link ${file}`);
  const fileIt = useMutation({
    mutationFn: (row: MissingRow) => commands.fileLocalFile(row.release, row.position, row.path),
    onMutate: linkRefusal.onMutate,
    onSuccess: (_result, row) => {
      completeMissingRow(row);
    },
    onError: (error, row, said) => {
      if (errorMessage(error).includes("already filed")) {
        completeMissingRow(row);
        return;
      }
      linkRefusal.onError(error, row, said);
    },
  });
  const remove = useMutation({
    mutationFn: (path: string) => commands.deleteUntracked(path),
    ...failureToast((path: string) => ({
      key: `maintenance-delete:${path}`,
      title: `Could not delete ${pathFileName(path)}`,
    })),
    onSuccess: (_result, path) => {
      completeUntrackedRow(path);
    },
  });

  const nameCount = computed(() => rows.value.filter((row) => maintenanceRowIsName(row)).length);
  const rescuedCount = computed(() => missingOnDisk.value.length);
  const filingPath = computed(() => (fileIt.isPending.value ? fileIt.variables.value?.path : undefined));

  const running = ref(false);
  const stopRequested = ref(false);
  const progress = ref<string>();

  const runState: MaintenanceRunState = { running, stopRequested, progress };

  const startRename = () => {
    startRenameAllNames({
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
    stopRequested.value = true;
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

  const requestStop = async (stopping: Ref<boolean>, what: "scan" | "apply") => {
    const key = `maintenance-stop-${what}`;
    notify.dismiss(key);
    stopping.value = true;
    try {
      await commands.cancelCleanup();
    } catch (error) {
      stopping.value = false;
      notify.failure(what === "scan" ? "Could not stop the scan" : "Could not stop the apply", error, {
        key,
      });
    }
  };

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
    void requestStop(scanStopping, "scan");
  };

  const applyRetag = ref(true);
  const applyDelete = ref(true);
  const applyClearStale = ref(false);
  const setApplyRetag = (value: boolean) => {
    applyRetag.value = value;
  };
  const setApplyDelete = (value: boolean) => {
    applyDelete.value = value;
  };
  const setApplyClearStale = (value: boolean) => {
    applyClearStale.value = value;
  };
  const applyStopping = ref(false);
  const applySettled = ref(false);

  const applyProgress = computed(() =>
    maintenanceOp.current?.op === "apply" ? maintenanceOp.current : null,
  );
  const scanProgress = computed(() => (maintenanceOp.current?.op === "scan" ? maintenanceOp.current : null));
  const applyProgressLabel = computed(() =>
    applyProgress.value !== null ? maintenanceOpLabel.value : "Applying bulk plan",
  );
  const applyProgressDetail = computed(() =>
    applyProgress.value !== null ? maintenanceOpDetail.value : undefined,
  );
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

  const patchPlanRemaining = (tagPlanDone: number, deleted: number, cleared: number) => {
    const key = ["library-maintenance", scope.value] as const;
    const current = queryClient.getQueryData<MaintenanceDto>(key);
    if (current === undefined) {
      return;
    }
    queryClient.setQueryData(key, {
      ...current,
      tagChanges: Math.max(0, current.tagChanges - tagPlanDone),
      deletions: Math.max(0, current.deletions - deleted),
    });
    if (cleared > 0) {
      const broken = brokenRows.value;
      const limit = Math.min(cleared, broken.length);
      for (let index = 0; index < limit; index += 1) {
        const row = broken[index];
        if (row !== undefined) {
          completeAuditRow(row);
        }
      }
    }
    if (tagPlanDone > 0) {
      let left = tagPlanDone;
      for (const row of rows.value.filter((r) => maintenanceRowIsTag(r))) {
        if (left === 0) {
          break;
        }
        completeAuditRow(row);
        left -= 1;
      }
    }
  };

  const apply = useMutation({
    onMutate: () => {
      notify.dismiss(MAINTENANCE_APPLY_TOAST);
    },
    mutationFn: (jsonPath: string) => {
      markMaintenanceOpRunning("apply");
      return commands.applyLibraryMaintenance(jsonPath, {
        retag: applyRetag.value,
        deleteCopies: applyDelete.value,
        clearStaleRefs: applyClearStale.value,
      } satisfies MaintenanceApplyOptions);
    },
    onSuccess: (data) => {
      const tagged = applyRetag.value ? data.tagged : 0;
      const deleted = applyDelete.value ? data.deleted : 0;
      const cleared = applyClearStale.value ? data.cleared : 0;
      // Retag walks the saved plan. Writes can be 0 when paths are already correct or missing —
      // those items are still done once the pass finishes (same as clear-stale emptying the lane).
      const plannedTags = scanResult.value?.tagChanges ?? 0;
      const tagPlanDone = applyRetag.value && !data.canceled ? plannedTags : applyRetag.value ? tagged : 0;
      patchPlanRemaining(tagPlanDone, deleted, cleared);
      applySettled.value = true;
      const bits = [
        applyRetag.value && tagPlanDone > 0
          ? tagged > 0
            ? `retagged ${String(tagged)}`
            : `finished retag plan (${String(tagPlanDone)}, nothing left to write)`
          : null,
        deleted > 0 ? `deleted ${String(deleted)}` : null,
        cleared > 0 ? `cleared ${String(cleared)} broken references` : null,
      ].filter((part) => part !== null);
      reportMaintenanceApply({ ...data, changes: bits }, wayBack());
      window.setTimeout(() => {
        applySettled.value = false;
      }, ROW_SETTLE_MS);
    },
    onError: (error) => {
      notify.failure("Could not apply the bulk plan", error, {
        key: MAINTENANCE_APPLY_TOAST,
        action: wayBack(),
      });
    },
    onSettled: () => {
      applyStopping.value = false;
      if (maintenanceOp.current?.op === "apply" && maintenanceOp.current.status === "running") {
        resetMaintenanceOp();
      }
    },
  });

  const applyInFlight = computed(
    () => apply.isPending.value || (maintenanceOpRunning.value && applyProgress.value !== null),
  );

  const stopApply = () => {
    void requestStop(applyStopping, "apply");
  };

  const applyBulk = () => {
    const jsonPath = scanResult.value?.jsonPath;
    const tagChanges = scanResult.value?.tagChanges ?? 0;
    const deletions = scanResult.value?.deletions ?? 0;
    const staleClears = bulkStaleClears.value;
    if (jsonPath === undefined) {
      return;
    }
    const willTag = applyRetag.value && tagChanges > 0;
    const willDelete = applyDelete.value && deletions > 0;
    const willClear = applyClearStale.value && staleClears > 0;
    if (!willTag && !willDelete && !willClear) {
      return;
    }
    const parts = [
      willTag ? `retag up to ${String(tagChanges)} files` : null,
      willDelete ? `delete ${String(deletions)} listed copies` : null,
      willClear ? `clear ${String(staleClears)} broken references` : null,
    ].filter((part) => part !== null);
    const confirmed = window.confirm(
      `Apply: ${parts.join(" and ")}?\n\nOnly paths from the saved report are touched.`,
    );
    if (confirmed) {
      apply.mutate(jsonPath);
    }
  };

  const canApplySelected = computed(() =>
    canApplyMaintenanceSelection({
      tagChanges: scanResult.value?.tagChanges ?? 0,
      deletions: scanResult.value?.deletions ?? 0,
      staleClears: bulkStaleClears.value,
      applyRetag: applyRetag.value,
      applyDelete: applyDelete.value,
      applyClearStale: applyClearStale.value,
    }),
  );

  const applyLabel = computed(() =>
    maintenanceApplyLabel({
      tagChanges: scanResult.value?.tagChanges ?? 0,
      deletions: scanResult.value?.deletions ?? 0,
      staleClears: bulkStaleClears.value,
      applyRetag: applyRetag.value,
      applyDelete: applyDelete.value,
      applyClearStale: applyClearStale.value,
    }),
  );

  const orphanInspector = ref<OrphanInspectorState | null>(null);

  const openOrphanInspector = (folder: string, paths: string[]) => {
    orphanInspector.value = createOrphanInspector(folder, paths);
  };
  const closeOrphanInspector = () => {
    orphanInspector.value = null;
  };
  const setOrphanScope = (scope: ScopeDto) => {
    if (orphanInspector.value === null) {
      return;
    }
    orphanInspector.value = withOrphanScope(orphanInspector.value, scope);
  };
  const setOrphanTitle = (title: string) => {
    if (orphanInspector.value === null) {
      return;
    }
    orphanInspector.value = withOrphanTitle(orphanInspector.value, title);
  };
  const selectOrphanDiscogs = (match: MatchDto) => {
    if (orphanInspector.value === null) {
      return;
    }
    orphanInspector.value = withOrphanDiscogs(orphanInspector.value, match);
  };

  const adoptOrphan = useMutation({
    mutationFn: (args: { folder: string; discogsRelease: number; scope: ScopeDto }) =>
      commands.adoptOrphanFolder(args.folder, args.discogsRelease, args.scope),
    ...failureToast((args: { folder: string; discogsRelease: number; scope: ScopeDto }) => ({
      key: `maintenance-adopt:${args.folder}`,
      title: `Could not adopt ${pathFileName(args.folder)}`,
    })),
    onSuccess: (result, args) => {
      notify.success("Folder adopted", { key: "maintenance-adopt", description: pathFileName(args.folder) });
      settleRow(orphanRowKey(args.folder), () => {
        resolvedOrphans.value = [...resolvedOrphans.value, args.folder];
      });
      closeOrphanInspector();
      void router.push({ name: "release", params: { id: String(result.release) } });
    },
  });

  const dupeInspector = ref<DuplicateDto | null>(null);
  const extraInspector = ref<{ release: number; folder: string; paths: string[] } | null>(null);
  const extraSelection = ref<ReadonlySet<string>>(new Set());

  const openDupeInspector = (group: DuplicateDto) => {
    dupeInspector.value = group;
    const copies = group.copyPaths ?? [];
    if (dupeKeeper(group) === undefined && copies.length > 0) {
      const first = copies[0];
      if (first !== undefined) {
        pickDupeKeeper(group, first);
      }
    }
  };
  const closeDupeInspector = () => {
    dupeInspector.value = null;
  };

  const openExtraInspector = (release: number, folder: string, paths: string[]) => {
    extraInspector.value = { release, folder, paths };
    extraSelection.value = new Set();
  };
  const closeExtraInspector = () => {
    extraInspector.value = null;
    extraSelection.value = new Set();
  };

  const setExtraSelected = (path: string, selected: boolean) => {
    const next = new Set(extraSelection.value);
    if (selected) {
      next.add(path);
    } else {
      next.delete(path);
    }
    extraSelection.value = next;
  };

  const deleteExtraSelection = () => {
    const paths = [...extraSelection.value];
    if (paths.length === 0) {
      return;
    }
    const preview = paths.map((path) => pathInLibrary(path, libraryRoot.value)).join("\n");
    if (
      window.confirm(
        `Delete ${maintenanceFilesLabel(paths.length)} from the library?\n\n${preview}\n\nThis cannot be undone.`,
      )
    ) {
      deleteUntrackedFiles({ paths, untick, state: runState, completeUntrackedRow });
      closeExtraInspector();
    }
  };

  const displayPath = (path: string) => pathInLibrary(path, libraryRoot.value);

  const confirmDelete = (path: string) => {
    if (window.confirm(`Delete this file from the library?\n\n${displayPath(path)}`)) {
      remove.mutate(path);
    }
  };

  const {
    selected,
    isSelected,
    toggleSelected,
    selectableKeys,
    allSelected,
    toggleAllSelected,
    clearSelection,
  } = createSelectionState({
    lane: resolvedLane,
    nameRows: rows,
    brokenRows,
    missingPaths: missingOnDisk,
    untrackedPaths: untracked,
  });

  const untick = (key: string) => {
    toggleSelected(key, false);
  };

  const thumbUrlFor = (release: number): string | null => {
    const entry = view.value?.thumbs?.find((thumb) => thumb.release === release);
    return entry?.thumbUrl ?? null;
  };

  const openPathLog = async (kind: "deletes" | "renames") => {
    const path = kind === "deletes" ? view.value?.deleteLogPath : view.value?.renameLogPath;
    await openLibraryPathLog(kind, path);
  };

  const runSelectedNames = (kind: "rename" | "tag") => {
    runSelectedNameActions({
      kind,
      selected: selected.value,
      rows: rows.value,
      state: runState,
      completeAuditRow,
      untick,
    });
  };

  const runSelectedBroken = () => {
    runSelectedBrokenActions({
      selected: selected.value,
      rows: brokenRows.value,
      state: runState,
      completeAuditRow,
      untick,
    });
  };

  const runSelectedMissing = () => {
    runSelectedMissingActions({
      selected: selected.value,
      rows: missingOnDisk.value,
      state: runState,
      completeMissingRow,
      untick,
    });
  };

  const runSelectedUntracked = () => {
    runSelectedUntrackedActions({
      selected: selected.value,
      rows: untracked.value,
      state: runState,
      completeUntrackedRow,
      untick,
    });
  };

  const resetLaneEphemeral = () => {
    resetRows();
    droppedDupes.value = [];
    dupeKeepers.value = {};
    resolvedOrphans.value = [];
    running.value = false;
    stopRequested.value = false;
    progress.value = undefined;
    scanStopping.value = false;
    applyStopping.value = false;
    applySettled.value = false;
    applyRetag.value = true;
    applyDelete.value = true;
    applyClearStale.value = false;
    droppingDupes.value = false;
    orphanInspector.value = null;
    dupeInspector.value = null;
    extraInspector.value = null;
    extraSelection.value = new Set();
    rename.reset();
    tag.reset();
    clearStale.reset();
    fileIt.reset();
    remove.reset();
    apply.reset();
    adoptOrphan.reset();
  };

  bindMaintenanceSessionIdentity(scope, scanResult, resetLaneEphemeral);

  return {
    maintenance,
    reports,
    scope,
    view,
    scanResult,
    maintenanceReports,
    refresh,
    scanAll,
    summaryCells,
    fixedSinceScan,
    resolvedLane,
    tabItems,
    laneCounts,
    rows,
    brokenRows,
    missingOnDisk,
    untracked,
    progress,
    running,
    scanStopping,
    stopScan,
    rename,
    tag,
    clearStale,
    duplicateGroups,
    dupeKeeper,
    pickDupeKeeper,
    dropOtherDuplicateCopies,
    dupeKey,
    missingForPath,
    fileIt,
    remove,
    filingPath,
    nameCount,
    rescuedCount,
    startRename,
    startFileAll,
    stop,
    check,
    refreshTracklist,
    apply,
    applyBulk,
    applyRetag,
    applyDelete,
    applyClearStale,
    bulkStaleClears,
    setApplyRetag,
    setApplyDelete,
    setApplyClearStale,
    applyStopping,
    stopApply,
    applyLabel,
    applySettled,
    applyProgress,
    applyProgressLabel,
    applyProgressDetail,
    applyInFlight,
    scanProgress,
    scanProgressLabel,
    scanProgressDetail,
    canApplySelected,
    isRowSettling,
    auditRowKey,
    missingRowKey,
    untrackedRowKey,
    orphanRowKey,
    dupeGroupRowKey,
    droppingDupes,
    openMaintenanceReport,
    displayPath,
    libraryRoot,
    dupeInspector,
    extraInspector,
    extraSelection,
    openDupeInspector,
    closeDupeInspector,
    openExtraInspector,
    closeExtraInspector,
    setExtraSelected,
    deleteExtraSelection,
    orphanFolders,
    orphanInspector,
    openOrphanInspector,
    closeOrphanInspector,
    setOrphanScope,
    setOrphanTitle,
    selectOrphanDiscogs,
    adoptOrphan,
    confirmDelete,
    selected,
    isSelected,
    toggleSelected,
    allSelected,
    toggleAllSelected,
    clearSelection,
    selectableKeys,
    thumbUrlFor,
    openPathLog,
    runSelectedNames,
    runSelectedBroken,
    runSelectedMissing,
    runSelectedUntracked,
    errorMessage,
    files: maintenanceFilesLabel,
    classLabel: maintenanceClassLabel,
    classTone: maintenanceClassTone,
    isName: maintenanceRowIsName,
    isTag: maintenanceRowIsTag,
  };
};

export type MaintenancePageContext = ReturnType<typeof useMaintenancePage>;
