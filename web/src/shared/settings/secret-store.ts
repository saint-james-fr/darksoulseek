import { inShell } from "@/shared/ipc";

/** Where a saved token or password stays: the same `secrets.json` in the data folder, on this computer or on the server. */
export const secretStore = (): string =>
  inShell() ? "in a private file in the app's data folder" : "on this server";
