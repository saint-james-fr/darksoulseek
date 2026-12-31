import type { MaintenanceAppliedDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";

import { maintenanceFilesLabel } from "./maintenance-page-batch";

export const maintenanceApplyLabel = (args: {
  tagChanges: number;
  deletions: number;
  staleClears: number;
  applyRetag: boolean;
  applyDelete: boolean;
  applyClearStale: boolean;
}): string => {
  const parts = [
    args.applyRetag && args.tagChanges > 0 ? `Retag ${maintenanceFilesLabel(args.tagChanges)}` : null,
    args.applyDelete && args.deletions > 0 ? `Delete ${maintenanceFilesLabel(args.deletions)}` : null,
    args.applyClearStale && args.staleClears > 0
      ? `Clear ${maintenanceFilesLabel(args.staleClears)} broken refs`
      : null,
  ].filter((part) => part !== null);
  if (parts.length === 0) {
    return args.tagChanges + args.deletions + args.staleClears === 0
      ? "Nothing left in this report"
      : "Turn on an action above";
  }
  return parts.join(" · ");
};

export const canApplyMaintenanceSelection = (args: {
  tagChanges: number;
  deletions: number;
  staleClears: number;
  applyRetag: boolean;
  applyDelete: boolean;
  applyClearStale: boolean;
}): boolean =>
  (args.applyRetag && args.tagChanges > 0) ||
  (args.applyDelete && args.deletions > 0) ||
  (args.applyClearStale && args.staleClears > 0);

export const MAINTENANCE_APPLY_TOAST = "maintenance-apply";

/** Says how a bulk apply ended: what it changed, and the first of what it could not. */
export const reportMaintenanceApply = (
  { tagged, deleted, cleared, failed, canceled }: MaintenanceAppliedDto,
  action: { label: string; run: () => void } | undefined,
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
    [title, { key: MAINTENANCE_APPLY_TOAST, action, description: lines.join(" ") }] as const;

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
