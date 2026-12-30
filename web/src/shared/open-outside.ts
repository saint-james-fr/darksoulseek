import { openInBrowser, revealInFileManager } from "@/shared/ipc";

import { notify } from "./notify";

const say = async (title: string, open: () => Promise<void>) => {
  // One place for every link or folder: the next try takes the last refusal away.
  notify.dismiss(title);
  try {
    await open();
  } catch (error) {
    notify.failure(title, error, { key: title });
  }
};

/** Opens a page in the user's browser, and says so when it did not open. */
export const openLink = (url: string) => say("The browser did not open", () => openInBrowser(url));

/** Shows a file or folder in the file manager, and says so when it did not open. */
export const openFolder = (path: string) =>
  say("The file manager did not open", () => revealInFileManager(path));
