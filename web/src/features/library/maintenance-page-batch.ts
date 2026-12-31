import type { Ref } from "vue";

import { type BulkWords, reportBulk } from "@/shared/bulk-outcome";
import { errorMessage, type BatchResultDto, type BatchRowDto } from "@/shared/ipc";
import { notify } from "@/shared/notify";

import { pathFileName } from "./maintenance-display";

const MAINTENANCE_BATCH_CHUNK = 25;

export const maintenanceFilesLabel = (count: number): string =>
  `${String(count)} ${count === 1 ? "file" : "files"}`;

const toBatchRow = ({ release, position, path }: BatchRowDto): BatchRowDto => ({ release, position, path });

type SendBatch = (rows: BatchRowDto[]) => Promise<BatchResultDto>;

/** Sends a batch, and says when the files moved but other apps cannot be told. */
const sendBatch = async (rows: readonly BatchRowDto[], send: SendBatch) => {
  const result = await send(rows.map(toBatchRow));
  if (result.logError !== null) {
    notify.warning("The files moved, but the rename log could not be written", {
      key: "maintenance-rename-log",
      description: result.logError,
      duration: "persistent",
    });
  }
  return result;
};

/** One row's own button: a batch of one, whose refusal is the command's. */
export const sendRow = async (row: BatchRowDto, send: SendBatch) => {
  const { failed } = await sendBatch([row], send);
  if (failed[0] !== undefined) {
    throw new Error(failed[0].error);
  }
};

/** The run the page shows while it lasts. How it ended is a toast, so it is told wherever the user is by then. */
export type MaintenanceRunState = {
  running: Ref<boolean>;
  stopRequested: Ref<boolean>;
  progress: Ref<string | undefined>;
};

type Run<T extends { path: string }> = {
  /** "Renaming": what the progress line says. */
  verb: string;
  words: BulkWords;
  targets: readonly T[];
  settle: (row: T) => void;
  state: MaintenanceRunState;
};

const start = <T extends { path: string }>({ verb, targets, state }: Run<T>) => {
  state.running.value = true;
  state.stopRequested.value = false;
  state.progress.value = `${verb} ${maintenanceFilesLabel(targets.length)}…`;
};

const advance = <T extends { path: string }>({ verb, targets, state }: Run<T>, tried: number) => {
  state.progress.value = `${verb} ${String(tried)} of ${String(targets.length)}…`;
};

const finish = <T extends { path: string }>(
  { words, targets, state }: Run<T>,
  done: number,
  refused: string[],
) => {
  state.running.value = false;
  state.progress.value = undefined;
  reportBulk(words, targets.length, refused, {
    done,
    note: state.stopRequested.value ? "Stopped before the end." : undefined,
  });
};

const refusal = (row: { path: string }, reason: string) => `${pathFileName(row.path)}: ${reason}`;

/** Sends the rows in chunks, for the commands that take many at once. */
export const runMaintenanceBatch = async <T extends BatchRowDto>(run: Run<T>, send: SendBatch) => {
  const { targets, settle, state } = run;
  // One run at a time: a confirmation can be answered after another run began.
  if (state.running.value) {
    return;
  }
  start(run);
  let changed = 0;
  const refused: string[] = [];

  for (let index = 0; index < targets.length; index += MAINTENANCE_BATCH_CHUNK) {
    if (state.stopRequested.value) {
      break;
    }
    const chunk = targets.slice(index, index + MAINTENANCE_BATCH_CHUNK);
    const find = (row: { release: number; position: string }) =>
      chunk.find((each) => each.release === row.release && each.position === row.position);
    try {
      const result = await sendBatch(chunk, send);
      for (const done of result.done) {
        const row = find(done);
        if (row !== undefined) {
          settle(row);
        }
      }
      changed += result.done.length;
      for (const failed of result.failed) {
        refused.push(refusal(find(failed) ?? { path: failed.position }, failed.error));
      }
      advance(run, changed + refused.length);
    } catch (failure) {
      refused.push(errorMessage(failure));
      break;
    }
  }
  finish(run, changed, refused);
};

/** Sends one command per row, in order. A refused row does not stop the ones after it. */
export const runMaintenanceEach = async <T extends { path: string }>(
  run: Run<T>,
  send: (row: T) => Promise<unknown>,
) => {
  const { targets, settle, state } = run;
  // One run at a time: a confirmation can be answered after another run began.
  if (state.running.value) {
    return;
  }
  start(run);
  let changed = 0;
  const refused: string[] = [];
  for (const row of targets) {
    if (state.stopRequested.value) {
      break;
    }
    try {
      await send(row);
      settle(row);
      changed += 1;
    } catch (failure) {
      refused.push(refusal(row, errorMessage(failure)));
    }
    advance(run, changed + refused.length);
  }
  finish(run, changed, refused);
};
