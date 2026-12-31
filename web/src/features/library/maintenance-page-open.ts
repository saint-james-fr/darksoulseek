import { commands, downloadTextFile, inShell } from "@/shared/ipc";
import { notify } from "@/shared/notify";
import { saveReport } from "@/shared/save-report";

import { reportStemFromPath } from "./maintenance-display";

/** Open text in a new tab, or force a download when the popup is blocked. */
const openTextBlob = (text: string, type: string, downloadName: string): void => {
  const url = URL.createObjectURL(new Blob([text], { type }));
  // Not opened with "noopener": the answer is then null even when the tab opened, and the file was saved as well.
  const popup = window.open(url, "_blank");
  if (popup === null) {
    URL.revokeObjectURL(url);
    downloadTextFile(downloadName, text, type);
    return;
  }
  popup.opener = null;
  window.setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 60_000);
};

export const openMaintenanceReportFile = async (
  format: "md" | "json",
  session: { reportPath: string; jsonPath: string },
): Promise<void> => {
  const id = reportStemFromPath(format === "md" ? session.reportPath : session.jsonPath);
  if (inShell()) {
    await saveReport(id, format);
    return;
  }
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

/** Opens a path log in a new tab. The desktop window has no tabs, so there it says where the log is. */
export const openLibraryPathLog = async (
  kind: "deletes" | "renames",
  path: string | undefined,
): Promise<void> => {
  const deletes = kind === "deletes";
  const key = `maintenance-log:${kind}`;
  notify.dismiss(key);
  try {
    const text = await commands.readLibraryPathLog(kind);
    if (text === "") {
      notify.info(deletes ? "Nothing has been deleted yet" : "Nothing has been renamed yet", { key });
      return;
    }
    if (inShell()) {
      notify.info(`The ${deletes ? "deletion" : "rename"} log is on this computer`, {
        key,
        description: path,
        // Long enough to select the path and copy it.
        duration: "persistent",
      });
      return;
    }
    const name = deletes ? "library-deletes.tsv" : "library-renames.tsv";
    openTextBlob(text, "text/tab-separated-values;charset=utf-8", name);
  } catch (error) {
    notify.failure(`Could not open the ${deletes ? "deletion" : "rename"} log`, error, { key });
  }
};
