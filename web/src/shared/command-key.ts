/** The machine in front of the user, which is not always the one the daemon runs on. */
const isApple = () => /Mac|iPhone|iPad/.test(navigator.userAgent);

/** A shortcut as this machine's user reads it: `⌘K`, or `Ctrl+K` on Windows and Linux. */
export const shortcutLabel = (key: string) => (isApple() ? `⌘${key}` : `Ctrl+${key}`);

/** The same shortcut for `aria-keyshortcuts`. */
export const ariaShortcut = (key: string) => (isApple() ? `Meta+${key}` : `Control+${key}`);

/**
 * True when the command key, and no other modifier, is held. Only this machine's own key counts: Ctrl+K deletes to the
 * end of the line in a Mac text field, and the Windows key belongs to the system. AltGr arrives as Ctrl+Alt.
 */
export const hasCommandKey = (event: KeyboardEvent) =>
  !event.altKey &&
  !event.shiftKey &&
  (isApple() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey);
