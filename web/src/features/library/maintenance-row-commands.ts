import { useMutation } from "@tanstack/vue-query";

import { failureToast } from "@/shared/failure-toast";
import { commands, type HealthRowDto } from "@/shared/ipc";

import { pathFileName } from "./maintenance-display";
import { sendRow } from "./maintenance-page-batch";

type MissingRow = { release: number; position: string; path: string; title: string };

/** The verb of one row in each lane. The page owns the rows; these say when one is done or why it was refused. */
export const useMaintenanceRowCommands = ({
  completeAuditRow,
  completeMissingRow,
  completeUntrackedRow,
}: {
  completeAuditRow: (row: HealthRowDto) => void;
  completeMissingRow: (row: { path: string }) => void;
  completeUntrackedRow: (path: string) => void;
}) => {
  /** One toast per file and verb. What went through is the row's own "Done", so only a refusal is raised. */
  const fileRefusal = <Row extends { path: string }>(action: string, describe: (file: string) => string) =>
    failureToast((row: Row) => ({
      key: `maintenance-${action}:${row.path}`,
      title: `Could not ${describe(pathFileName(row.path))}`,
    }));

  const rename = useMutation({
    mutationFn: (row: HealthRowDto) => sendRow(row, (rows) => commands.renameTracks(rows)),
    ...fileRefusal<HealthRowDto>("rename", (file) => `rename ${file}`),
    onSuccess: (_result, row) => {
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
  const clearStale = useMutation({
    mutationFn: (row: HealthRowDto) => commands.clearStaleFiled(row.release, row.position),
    ...fileRefusal<HealthRowDto>("clear", (file) => `clear the reference to ${file}`),
    onSuccess: (_result, row) => {
      completeAuditRow(row);
    },
  });
  const fileIt = useMutation({
    mutationFn: (row: MissingRow) => sendRow(row, (rows) => commands.fileTracks(rows)),
    ...fileRefusal<MissingRow>("link", (file) => `link ${file}`),
    onSuccess: (_result, row) => {
      completeMissingRow(row);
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

  return { rename, tag, clearStale, fileIt, remove };
};
