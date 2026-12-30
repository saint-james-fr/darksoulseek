import { openInBrowser } from "@/shared/ipc";

import { notify } from "./notify";

const TITLE = "The browser did not open";

/** Opens a page in the user's browser, and says so when it did not open. */
export const openLink = async (url: string) => {
  // One place for every link: the next try takes the last refusal away.
  notify.dismiss(TITLE);
  try {
    await openInBrowser(url);
  } catch (error) {
    notify.failure(TITLE, error, { key: TITLE });
  }
};
