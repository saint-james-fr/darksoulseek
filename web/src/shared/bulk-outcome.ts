import { notify } from "./notify";

/** What a bulk run did, in words that follow a count: "3 hunts stopped". */
export type BulkWords = { one: string; many: string; done: string };

/** Reports a run that sent one command per item: what went through, and what the first refusal said. */
export const reportBulk = (
  { one, many, done }: BulkWords,
  total: number,
  refused: readonly string[],
  key = `bulk:${many} ${done}`,
) => {
  const count = total - refused.length;
  const [first, ...others] = refused;
  if (first === undefined) {
    notify.success(`${count.toLocaleString()} ${count === 1 ? one : many} ${done}`, { key });
    return;
  }
  const title = `${count.toLocaleString()} of ${total.toLocaleString()} ${total === 1 ? one : many} ${done}`;
  const options = {
    key,
    description: others.length === 0 ? first : `${first} (and ${String(others.length)} more)`,
  };
  if (count === 0) {
    notify.error(title, options);
  } else {
    notify.warning(title, options);
  }
};
