import { confirm } from "@tauri-apps/plugin-dialog";

import { inShell } from "./transport";

let asking = false;

/**
 * "Are you sure?": the system dialog in the desktop app, the browser's own in a browser. Only a clear yes is `true`:
 * a dialog that cannot open, or a second question while one is open, is a no.
 *
 * Never `window.confirm`: the dialog plugin replaces it in the desktop window with one that returns a promise, which
 * is always truthy, so the action runs before anyone has answered. Lint refuses it (`no-alert`).
 *
 * The page stays live while the dialog is open, so a caller reads what it will act on before asking, not after.
 */
export const confirmAction = async (question: string): Promise<boolean> => {
  if (asking) {
    return false;
  }
  asking = true;
  try {
    // eslint-disable-next-line no-alert -- the one browser half, and it is a plain boolean there
    return inShell() ? await confirm(question, { kind: "warning" }) : window.confirm(question);
  } catch (error) {
    console.error("The confirmation could not be shown", error);
    return false;
  } finally {
    asking = false;
  }
};
