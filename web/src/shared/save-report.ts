import { commands, downloadTextFile, inShell, pickSavePath } from "@/shared/ipc";

import { notify } from "./notify";

export const REPORTS_TOAST = "library-reports";

/** Hands the user a copy of a report: a download in the browser, a save panel in the desktop app. */
export const saveReport = async (id: string, format: "md" | "json") => {
  notify.dismiss(REPORTS_TOAST);
  const filename = `${id}.${format}`;
  try {
    if (!inShell()) {
      const text = await commands.readLibraryReport(id, format);
      const mime = format === "md" ? "text/markdown;charset=utf-8" : "application/json;charset=utf-8";
      downloadTextFile(filename, text, mime);
      notify.success("Report downloaded", { key: REPORTS_TOAST, description: filename });
      return;
    }
    const destination = await pickSavePath(
      format === "md" ? "Save the report as Markdown" : "Save the report as JSON",
      filename,
    );
    if (destination === undefined) {
      return;
    }
    const path = await commands.saveReportCopy(id, format, destination);
    notify.success("Report saved", { key: REPORTS_TOAST, description: path });
  } catch (error) {
    notify.failure("Could not save the report", error, { key: REPORTS_TOAST });
  }
};
