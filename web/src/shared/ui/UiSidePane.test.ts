import { render, screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { defineComponent, ref } from "vue";

import UiSidePane from "./UiSidePane.vue";

const renderPane = (attributes = `title="Extra files" subtitle="Pick what to remove."`) => {
  render(
    defineComponent({
      components: { UiSidePane },
      setup: () => ({ open: ref(false) }),
      template: `<div>
        <button type="button" @click="open = true">Open it</button>
        <UiSidePane :open="open" ${attributes} @close="open = false">
          <p>The files</p>
          <template #footer><button type="button">Delete</button></template>
        </UiSidePane>
      </div>`,
    }),
  );
  return screen.getByRole("button", { name: "Open it" });
};

it("shows its title, subtitle, content and actions, and only while open", async () => {
  const opener = renderPane();
  expect(screen.queryByRole("complementary")).toBeNull();

  await userEvent.click(opener);
  const pane = within(await screen.findByRole("complementary", { name: "Extra files" }));
  expect(pane.getByRole("heading", { level: 2, name: "Extra files" })).toBeTruthy();
  expect(pane.getByText("Pick what to remove.")).toBeTruthy();
  expect(pane.getByText("The files")).toBeTruthy();
  expect(pane.getByRole("button", { name: "Delete" })).toBeTruthy();
});

it.each([
  ["Escape", () => userEvent.keyboard("{Escape}")],
  ["the close button", () => userEvent.click(screen.getByRole("button", { name: "Close" }))],
  ["the scrim", () => userEvent.click(screen.getByRole("button", { name: "Dismiss overlay" }))],
])("takes the focus, and gives it back when %s closes it", async (_, close) => {
  const opener = renderPane();
  await userEvent.click(opener);
  const pane = await screen.findByRole("complementary");
  await waitFor(() => {
    expect(document.activeElement).toBe(pane);
  });

  await close();
  await waitFor(() => {
    expect(screen.queryByRole("complementary")).toBeNull();
  });
  expect(document.activeElement).toBe(opener);
});

it("keeps a steady name when its title is a live line", async () => {
  await userEvent.click(renderPane(`title="12 sources" label="Sources"`));
  const pane = within(await screen.findByRole("complementary", { name: "Sources" }));
  expect(pane.getByRole("heading", { name: "12 sources" })).toBeTruthy();
  expect(pane.getByRole("button", { name: "Close sources" })).toBeTruthy();
});
