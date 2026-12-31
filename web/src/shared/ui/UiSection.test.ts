import { render, screen, within } from "@testing-library/vue";
import { expect, it } from "vitest";

import UiSection from "./UiSection.vue";

it("is a region named by its heading, with the note and the content in it", () => {
  render(UiSection, {
    props: { title: "Folders", note: "Where finished albums are filed." },
    slots: { default: "<button type='button'>Save</button>" },
  });

  const region = within(screen.getByRole("region", { name: "Folders" }));
  expect(region.getByRole("heading", { level: 2, name: "Folders" })).toBeTruthy();
  expect(region.getByText("Where finished albums are filed.")).toBeTruthy();
  expect(region.getByRole("button", { name: "Save" })).toBeTruthy();
});

it("names two sections on one page apart", () => {
  render({
    components: { UiSection },
    template: `<div><UiSection title="One" note="a" /><UiSection title="Two" note="b" /></div>`,
  });

  expect(screen.getByRole("region", { name: "One" })).toBeTruthy();
  expect(screen.getByRole("region", { name: "Two" })).toBeTruthy();
});
