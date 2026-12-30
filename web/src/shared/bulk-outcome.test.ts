import { expect, it } from "vitest";

import { reportBulk } from "./bulk-outcome";
import { toasts } from "./ui/toast-store";

const words = { one: "hunt", many: "hunts", done: "stopped" };

it.each([
  [1, [], "success", "1 hunt stopped", undefined],
  [3, [], "success", "3 hunts stopped", undefined],
  [3, ["A: offline"], "warning", "2 of 3 hunts stopped", "A: offline"],
  [4, ["A: offline", "B: busy", "C: busy"], "warning", "1 of 4 hunts stopped", "A: offline (and 2 more)"],
  [1, ["A: offline"], "error", "0 of 1 hunt stopped", "A: offline"],
  [2, ["A: offline", "B: busy"], "error", "0 of 2 hunts stopped", "A: offline (and 1 more)"],
] as const)("%d sent, refused %j: %s", (total, refused, tone, title, description) => {
  reportBulk(words, total, refused);
  expect(toasts.value).toHaveLength(1);
  expect(toasts.value[0]).toMatchObject({ tone, title });
  expect(toasts.value[0]?.description).toBe(description);
});

it("replaces the last outcome of the same verb", () => {
  reportBulk(words, 3, ["A: offline"]);
  reportBulk(words, 1, []);
  expect(toasts.value.map((toast) => toast.title)).toEqual(["1 hunt stopped"]);
});

it("counts what was never tried, and says why the run ended early", () => {
  reportBulk(words, 5, [], { done: 2, note: "Stopped before the end." });
  expect(toasts.value[0]).toMatchObject({
    tone: "info",
    title: "2 of 5 hunts stopped",
    description: "Stopped before the end.",
  });
});
