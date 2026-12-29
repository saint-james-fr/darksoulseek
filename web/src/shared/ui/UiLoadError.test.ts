import { fireEvent, render, screen } from "@testing-library/vue";
import { expect, it } from "vitest";

import UiLoadError from "./UiLoadError.vue";

it("announces the failure and asks again on demand", async () => {
  const view = render(UiLoadError, { props: { title: "Could not load transfers" } });
  expect(screen.getByRole("alert").textContent).toContain("Could not load transfers");
  await fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(view.emitted("retry")).toHaveLength(1);
});
