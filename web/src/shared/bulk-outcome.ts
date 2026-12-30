import { notify } from "./notify";

/** What a bulk run did, in words that follow a count: "3 hunts stopped". */
export type BulkWords = { one: string; many: string; done: string };

type BulkReport = {
  /** How many went through, when some items were never tried. */
  done?: number;
  /** A second line of its own, such as why the run ended early. */
  note?: string | undefined;
  key?: string;
};

/** Reports a run over many items: what went through, and what the first refusal said. */
export const reportBulk = (
  { one, many, done }: BulkWords,
  total: number,
  refused: readonly string[],
  report: BulkReport = {},
) => {
  const count = report.done ?? total - refused.length;
  const [first, ...others] = refused;
  const reason = others.length === 0 ? first : `${first ?? ""} (and ${others.length.toLocaleString()} more)`;
  const options = {
    key: report.key ?? `bulk:${many} ${done}`,
    description: [reason, report.note].filter((line) => line !== undefined).join(" ") || undefined,
  };
  if (count === total) {
    notify.success(`${count.toLocaleString()} ${count === 1 ? one : many} ${done}`, options);
    return;
  }
  const title = `${count.toLocaleString()} of ${total.toLocaleString()} ${total === 1 ? one : many} ${done}`;
  if (first === undefined) {
    notify.info(title, options);
  } else if (count === 0) {
    notify.error(title, options);
  } else {
    notify.warning(title, options);
  }
};
