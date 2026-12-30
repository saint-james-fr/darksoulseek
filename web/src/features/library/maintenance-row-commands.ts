import { useMutation } from "@tanstack/vue-query";

import { failureToast } from "@/shared/failure-toast";
import { commands, errorMessage, type HealthRowDto } from "@/shared/ipc";

import { pathFileName } from "./maintenance-display";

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

  return { rename, tag, clearStale, fileIt, remove };
};
