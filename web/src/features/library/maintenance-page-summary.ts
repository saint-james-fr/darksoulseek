import type { SummaryCell } from "@/shared/ui/summary-cell";

import { queryForMaintenanceLane } from "./maintenance-lanes";

type SummaryCounts = {
  agree: number;
  nameWrong: number;
  tagWrong: number;
  noTitleTag: number;
  missingFile: number;
  unreadable: number;
};

export const adjustSummaryForSettled = <T extends SummaryCounts>(
  base: T,
  settled: Record<string, number>,
): T => {
  const gone = (cls: string) => settled[cls] ?? 0;
  return {
    ...base,
    agree:
      base.agree +
      gone("name_wrong") +
      gone("tag_wrong") +
      gone("no_title_tag") +
      gone("title_wrong") +
      gone("disagree") +
      gone("missing_file") +
      gone("unreadable"),
    nameWrong: base.nameWrong - gone("name_wrong"),
    tagWrong: base.tagWrong - gone("tag_wrong"),
    noTitleTag: base.noTitleTag - gone("no_title_tag"),
    // A file cleared before another app took over is settled, but the scan no longer counts it.
    missingFile: Math.max(0, base.missingFile - gone("missing_file")),
    unreadable: base.unreadable - gone("unreadable"),
  };
};

export const buildMaintenanceSummaryCells = (args: {
  summary: SummaryCounts;
  issueCount: number;
  /** The Bulk plan tab's own count, so the strip and the tab it opens show one figure. */
  planCount: number;
  scope: number | null;
  reportCount: number;
  openReport: (format: "md" | "json") => void;
}): SummaryCell[] => {
  const cells: SummaryCell[] = [
    {
      label: "To fix",
      value: args.issueCount,
      icon: "alert",
      tone: args.issueCount > 0 ? "bad" : "ok",
    },
    { label: "Agree", value: args.summary.agree, icon: "check" },
  ];
  if (args.planCount > 0) {
    cells.push({
      label: "Bulk plan",
      value: args.planCount,
      icon: "music",
      to: { name: "library-maintenance", query: queryForMaintenanceLane("plan", args.scope) },
    });
  }
  if (args.reportCount > 0) {
    cells.push({
      label: "Report",
      value: args.reportCount,
      icon: "save",
      to: { name: "settings", query: { section: "tools" } },
      links: [
        {
          label: ".md",
          onClick: () => {
            args.openReport("md");
          },
        },
        {
          label: ".json",
          onClick: () => {
            args.openReport("json");
          },
        },
      ],
    });
  }
  return cells;
};
