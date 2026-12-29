import { inShell } from "@/shared/ipc";

/** Where a saved token or password stays: the desktop app has the system keychain, a server keeps its own file. */
export const secretStore = (): string => (inShell() ? "in the system keychain" : "on this server");
