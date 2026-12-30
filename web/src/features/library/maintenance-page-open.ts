import { commands, inShell } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import { openFolder } from "@/shared/open-outside";

import { reportStemFromPath } from "./maintenance-display";

/** Open text in a new tab, or force a download when the popup is blocked. */
const openTextBlob = (text: string, type: string, downloadName: string): void => {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const popup = window.open(url, "_blank", "noopener");
  if (popup === null) {
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = downloadName;
    anchor.rel = "noopener";
    anchor.click();
  }
  window.setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 60_000);
};

export const openMaintenanceReportFile = async (
  format: "md" | "json",
  session: { reportPath: string; jsonPath: string },
): Promise<void> => {
  const path = format === "md" ? session.reportPath : session.jsonPath;
  if (inShell()) {
    await openFolder(path);
    return;
  }
  const id = reportStemFromPath(path);
  const key = "maintenance-report";
  notify.dismiss(key);
  try {
    const text = await commands.readLibraryReport(id, format);
    const type = format === "md" ? "text/markdown;charset=utf-8" : "application/json;charset=utf-8";
    openTextBlob(text, type, `${id}.${format}`);
  } catch (error) {
    notify.failure("Could not open the report", error, { key });
  }
};

export const openLibraryPathLog = async (
  kind: "deletes" | "renames",
  shellPath: string | undefined,
): Promise<void> => {
  if (shellPath !== undefined && shellPath !== "" && inShell()) {
    await openFolder(shellPath);
    return;
  }
  const deletes = kind === "deletes";
  const key = `maintenance-log:${kind}`;
  notify.dismiss(key);
  try {
    const text = await commands.readLibraryPathLog(kind);
    if (text === "") {
      notify.info(deletes ? "Nothing has been deleted yet" : "Nothing has been renamed yet", { key });
      return;
    }
    const name = deletes ? "library-deletes.tsv" : "library-renames.tsv";
    openTextBlob(text, "text/tab-separated-values;charset=utf-8", name);
  } catch (error) {
    notify.failure(`Could not open the ${deletes ? "deletion" : "rename"} log`, error, { key });
  }
};
