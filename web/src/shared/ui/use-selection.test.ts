import { expect, it } from "vitest";
import { nextTick, ref } from "vue";

import { useSelection } from "./use-selection";

it("drops a ticked row that leaves the list, and does not bring the tick back with it", async () => {
  const shown = ref([1, 2, 3]);
  const selection = useSelection(
    () => shown.value,
    () => "list",
  );

  selection.toggleAll(true);
  expect(selection.size.value).toBe(3);

  shown.value = [1, 3];
  await nextTick();
  expect(selection.size.value).toBe(2);
  expect(selection.all.value).toBe(true);

  shown.value = [1, 2, 3];
  await nextTick();
  expect(selection.has(2)).toBe(false);
  expect(selection.all.value).toBe(false);
});

it("clears on another list, even for rows that list shows too", async () => {
  const tab = ref("a");
  const selection = useSelection(
    () => [1, 2],
    () => tab.value,
  );
  selection.toggle(1, true);

  tab.value = "b";
  await nextTick();

  expect(selection.size.value).toBe(0);
});
