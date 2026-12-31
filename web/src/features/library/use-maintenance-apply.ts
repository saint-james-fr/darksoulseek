import { useMutation } from "@tanstack/vue-query";
import { computed, reactive, ref, type ComputedRef } from "vue";

import {
  commands,
  confirmAction,
  type MaintenanceAppliedDto,
  type MaintenanceApplyOptions,
  type MaintenanceDto,
} from "@/shared/ipc";
import { notify } from "@/shared/notify";

import {
  maintenanceOp,
  maintenanceOpDetail,
  maintenanceOpLabel,
  markMaintenanceOpRunning,
  resetMaintenanceOp,
  stopMaintenanceOp,
} from "./maintenance-op-store";
import { maintenanceFilesLabel } from "./maintenance-page-batch";
import { ROW_SETTLE_MS } from "./maintenance-row-settle";

const APPLY_TOAST = "maintenance-apply";

type WayBack = { label: string; run: () => void } | undefined;

/** Says how a bulk apply ended: what it changed, and the first of what it could not. */
const reportMaintenanceApply = (
  { tagged, deleted, cleared, failed, canceled }: MaintenanceAppliedDto,
  action: WayBack,
) => {
  const changes = [
    tagged.length > 0 ? `retagged ${String(tagged.length)}` : null,
    deleted.length > 0 ? `deleted ${String(deleted.length)}` : null,
    cleared.length > 0 ? `cleared ${String(cleared.length)} broken references` : null,
  ].filter((part) => part !== null);
  const list = changes.join(", ");
  const changed = list === "" ? "Nothing was changed." : `${list.charAt(0).toUpperCase()}${list.slice(1)}.`;
  const [first, ...others] = failed;
  const say = (title: string, ...lines: string[]) =>
    [title, { key: APPLY_TOAST, action, description: lines.join(" ") }] as const;

  if (first !== undefined) {
    const more = others.length === 0 ? "" : ` (and ${others.length.toLocaleString()} more)`;
    notify.warning(...say("Bulk apply could not change every file", changed, `${first}${more}`));
  } else if (canceled) {
    notify.info(...say("Bulk apply stopped before the end", changed));
  } else if (changes.length === 0) {
    notify.info(...say("Nothing on disk needed changing", "Scan again to refresh this report."));
  } else {
    notify.success(...say("Bulk apply finished", changed, "Scan again to save a fresh report."));
  }
};

const everyPart = (): Required<MaintenanceApplyOptions> => ({
  retag: true,
  deleteCopies: true,
  clearStaleRefs: false,
});

/** The bulk plan of the scan on screen: what is left of it, which parts to run, and the run. */
export const useMaintenanceApply = ({
  scanResult,
  staleClears,
  settle,
  wayBack,
}: {
  scanResult: ComputedRef<MaintenanceDto | undefined>;
  staleClears: ComputedRef<number>;
  /** Takes what the apply names off the lists. */
  settle: (did: MaintenanceAppliedDto) => void;
  /** Where the toast leads when the apply ends behind another page. */
  wayBack: () => WayBack;
}) => {
  const options = reactive(everyPart());
  const choose = (part: keyof MaintenanceApplyOptions, on: boolean) => {
    options[part] = on;
  };

  const left = computed(() => ({
    tagChanges: scanResult.value?.tagChanges ?? 0,
    deletions: scanResult.value?.deletions ?? 0,
    staleClears: staleClears.value,
  }));
  const chosen = computed(() => ({
    tagChanges: options.retag ? left.value.tagChanges : 0,
    deletions: options.deleteCopies ? left.value.deletions : 0,
    staleClears: options.clearStaleRefs ? left.value.staleClears : 0,
  }));
  const total = (work: Record<string, number>) => Object.values(work).reduce((sum, count) => sum + count, 0);
  const canApply = computed(() => total(chosen.value) > 0);

  const label = computed(() => {
    const { tagChanges, deletions, staleClears: clears } = chosen.value;
    const parts = [
      tagChanges > 0 ? `Retag ${maintenanceFilesLabel(tagChanges)}` : null,
      deletions > 0 ? `Delete ${maintenanceFilesLabel(deletions)}` : null,
      clears > 0 ? `Clear ${maintenanceFilesLabel(clears)} broken refs` : null,
    ].filter((part) => part !== null);
    if (parts.length > 0) {
      return parts.join(" · ");
    }
    return total(left.value) === 0 ? "Nothing left in this report" : "Turn on an action above";
  });

  const stopping = ref(false);
  /** The button says so for a moment when an apply ends. */
  const settled = ref(false);

  const progress = computed(() => (maintenanceOp.current?.op === "apply" ? maintenanceOp.current : null));
  const progressLabel = computed(() =>
    progress.value === null ? "Applying bulk plan" : maintenanceOpLabel.value,
  );
  const progressDetail = computed(() => (progress.value === null ? undefined : maintenanceOpDetail.value));

  const apply = useMutation({
    onMutate: () => {
      notify.dismiss(APPLY_TOAST);
    },
    mutationFn: ({ jsonPath, parts }: { jsonPath: string; parts: MaintenanceApplyOptions }) => {
      markMaintenanceOpRunning("apply");
      return commands.applyLibraryMaintenance(jsonPath, parts);
    },
    onSuccess: (did, { jsonPath }) => {
      // A scan that ended meanwhile brought its own list.
      if (scanResult.value?.jsonPath === jsonPath) {
        settle(did);
      }
      settled.value = true;
      reportMaintenanceApply(did, wayBack());
      window.setTimeout(() => {
        settled.value = false;
      }, ROW_SETTLE_MS);
    },
    onError: (error) => {
      notify.failure("Could not apply the bulk plan", error, { key: APPLY_TOAST, action: wayBack() });
    },
    onSettled: () => {
      stopping.value = false;
      if (maintenanceOp.current?.op === "apply" && maintenanceOp.current.status === "running") {
        resetMaintenanceOp();
      }
    },
  });

  const inFlight = computed(() => apply.isPending.value || progress.value?.status === "running");

  const start = async () => {
    const jsonPath = scanResult.value?.jsonPath;
    if (jsonPath === undefined || !canApply.value) {
      return;
    }
    const { tagChanges, deletions, staleClears: clears } = chosen.value;
    const what = [
      tagChanges > 0 ? `retag up to ${String(tagChanges)} files` : null,
      deletions > 0 ? `delete ${String(deletions)} listed copies` : null,
      clears > 0 ? `clear ${String(clears)} broken references` : null,
    ].filter((part) => part !== null);
    // Read before asking: the page stays live behind the dialog.
    const parts = { ...options };
    if (
      await confirmAction(`Apply: ${what.join(" and ")}?\n\nOnly paths from the saved report are touched.`)
    ) {
      apply.mutate({ jsonPath, parts });
    }
  };

  const stop = () => {
    void stopMaintenanceOp("apply", stopping);
  };

  const reset = () => {
    Object.assign(options, everyPart());
    stopping.value = false;
    settled.value = false;
    apply.reset();
  };

  return {
    options,
    choose,
    left,
    label,
    canApply,
    inFlight,
    stopping,
    settled,
    progress,
    progressLabel,
    progressDetail,
    start,
    stop,
    reset,
  };
};
