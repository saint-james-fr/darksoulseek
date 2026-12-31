import type { WaitingFileDto } from "./ipc";

/**
 * Why finished downloads wait, each reason once: one missing drive holds back every file the same way. The app's own
 * words, as a sentence.
 */
export const waitingReasons = (files: readonly WaitingFileDto[]): string[] =>
  [...new Set(files.map(({ reason }) => reason))].map(
    (reason) => `${reason.charAt(0).toUpperCase()}${reason.slice(1)}.`,
  );
