/**
 * The daemon's account, from the browser's side: the desktop window never sees it.
 *
 * There is one account and one password. The first run creates it (sign up); after that the page only signs in. The
 * cookie the daemon sets is HttpOnly, so this module never reads it: it asks the daemon instead, with a command the
 * login gates.
 */
import { commands } from "@/shared/ipc";
import { inShell } from "@/shared/ipc/transport";

/** Whether this bundle is running without a Tauri shell around it. */
export const inBrowser = (): boolean => !inShell();

/** What the login page needs to know before it draws a form. */
export type AuthStatus = { configured: boolean; username: string | null; defaultAccount: boolean };

export const authStatus = async (): Promise<AuthStatus> => {
  const response = await fetch("/auth/status");
  if (!response.ok) {
    throw new Error(`The server answered with an error (${String(response.status)}). Try again.`);
  }
  return (await response.json()) as AuthStatus;
};

/** Whether the daemon answers as this browser's session. Anything short of an answer is "not signed in". */
export const signedIn = async (): Promise<boolean> => {
  try {
    await commands.getAppInfo();
    return true;
  } catch {
    return false;
  }
};

/** The daemon's own sentence for a refusal, when it sent one. */
const failure = async (response: Response): Promise<Error> => {
  const body = (await response.json().catch(() => ({}))) as { message?: string };
  return new Error(
    body.message ?? `The server answered with an error (${String(response.status)}). Try again.`,
  );
};

/** What to show when a request failed. The browser reports a server that cannot be reached as a `TypeError`. */
export const failureText = (error: unknown): string =>
  error instanceof Error && !(error instanceof TypeError)
    ? error.message
    : "The server did not answer. Check that darksoulseek is running, then try again.";

/** What a login attempt did. */
type SignIn = "ok" | "wrong" | "throttled";

export const signIn = async (username: string, password: string): Promise<SignIn> => {
  const response = await fetch("/login", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ username, password }),
  });
  if (response.ok) {
    return "ok";
  }
  if (response.status === 429) {
    return "throttled";
  }
  if (response.status === 401) {
    return "wrong";
  }
  throw await failure(response);
};

/** What creating the first account did. `taken` means a browser raced us: sign in instead. */
type Register = "ok" | "taken" | "invalid";

export const register = async (username: string, password: string): Promise<Register> => {
  const response = await fetch("/register", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ username, password }),
  });
  if (response.ok) {
    return "ok";
  }
  if (response.status === 409) {
    return "taken";
  }
  if (response.status === 400) {
    return "invalid";
  }
  throw await failure(response);
};

/** The daemon's own rule for a new password; it refuses a shorter one whatever the form says. */
export const MIN_PASSWORD_LENGTH = 8;

const EXPIRED_KEY = "session-ended";

/** Back to the sign-in page, which says why: the session ended, nothing the user typed was wrong. */
export const endSession = (): void => {
  sessionStorage.setItem(EXPIRED_KEY, "1");
  window.location.reload();
};

/** Whether the page was just sent to sign in by `endSession`. Reading it clears it. */
export const takeSessionEnded = (): boolean => {
  const ended = sessionStorage.getItem(EXPIRED_KEY) !== null;
  sessionStorage.removeItem(EXPIRED_KEY);
  return ended;
};

/** What changing the signed-in account did. `wrong` means the current password did not match. */
type Change = "ok" | "wrong" | "invalid" | "expired";

/**
 * Replaces the signed-in account. Used by the forced first-run setup and by Settings → Profile. The daemon ends every
 * session and signs this browser back in under the new account.
 */
export const changeCredentials = async (
  currentPassword: string,
  username: string,
  password: string,
): Promise<Change> => {
  const response = await fetch("/api/change_credentials", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ currentPassword, username, password }),
  });
  if (response.ok) {
    return "ok";
  }
  if (response.status === 401) {
    return "expired";
  }
  if (response.status === 400) {
    return "invalid";
  }
  const refusal = (await response
    .clone()
    .json()
    .catch(() => ({}))) as { code?: string };
  if (refusal.code === "wrong_password") {
    return "wrong";
  }
  throw await failure(response);
};

/** Ends the session and reloads into the login page. The daemon clears the cookie; the page must forget its data. */
export const signOut = async (): Promise<void> => {
  await fetch("/api/logout", { method: "POST" });
  window.location.reload();
};
