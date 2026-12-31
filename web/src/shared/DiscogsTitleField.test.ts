import { VueQueryPlugin } from "@tanstack/vue-query";
import { render, screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { defineComponent, ref } from "vue";

import type { MatchDto } from "@/shared/ipc";
import { mockCommands } from "@/shared/ipc/testing";

import DiscogsTitleField from "./DiscogsTitleField.vue";

const hit: MatchDto = {
  discogs: 2001,
  artist: "Broadcast",
  title: "Tender Buttons",
  year: 2005,
  label: "Warp",
  format: null,
  catalogNumber: null,
  thumbUrl: null,
};

/** The field as its pages use it: typing drops the pick, picking a hit sets it. */
const renderField = (browse: boolean) => {
  const searchDiscogs = vi.fn(() => [hit]);
  mockCommands({ searchDiscogs });
  const Page = defineComponent({
    components: { DiscogsTitleField },
    setup: () => {
      const title = ref("Tender");
      const picked = ref<MatchDto | null>(null);
      const typed = (value: string) => {
        title.value = value;
        picked.value = null;
      };
      return { browse, title, picked, typed };
    },
    template: `<div>
      <DiscogsTitleField
        artist="Broadcast" :model-value="title" :selected="picked" :browse="browse"
        @update:model-value="typed" @select="picked = $event"
      />
      <button type="button">Elsewhere</button>
    </div>`,
  });
  render(Page, { global: { plugins: [VueQueryPlugin] } });
  return { searchDiscogs, field: screen.getByRole("textbox", { name: "Release title" }) };
};

const list = () => screen.queryByRole("listbox", { name: "Discogs releases" });

it("asks Discogs for the artist and the title together", async () => {
  const { searchDiscogs, field } = renderField(false);
  await userEvent.type(field, " Buttons");
  await vi.waitFor(() => {
    expect(searchDiscogs).toHaveBeenLastCalledWith({ query: "Broadcast Tender Buttons", limit: 6 });
  });
});

it("lists nothing in a search form until the field has the focus, and closes on a pick", async () => {
  const { searchDiscogs, field } = renderField(false);
  await vi.waitFor(() => {
    expect(searchDiscogs).toHaveBeenCalled();
  });
  expect(list()).toBeNull();

  await userEvent.click(field);
  await userEvent.click(await screen.findByRole("option", { name: /Tender Buttons/ }));
  expect(list()).toBeNull();
  // The page shows the link itself: the field adds no card.
  expect(screen.queryByText("Broadcast — Tender Buttons")).toBeNull();
});

it("lists again when the user types after a pick, without leaving the field first", async () => {
  const { field } = renderField(false);
  await userEvent.click(field);
  await userEvent.click(await screen.findByRole("option", { name: /Tender Buttons/ }));

  await userEvent.type(field, "x");
  expect(await screen.findByRole("option", { name: /Tender Buttons/ })).toBeTruthy();
});

it("shows the hits without the focus when browsing, then the pick as a card", async () => {
  const { field } = renderField(true);
  await userEvent.click(await screen.findByRole("option", { name: /Tender Buttons/ }));
  expect(list()).toBeNull();
  expect(screen.getByText("Broadcast — Tender Buttons")).toBeTruthy();

  await userEvent.type(field, "x");
  expect(await screen.findByRole("option", { name: /Tender Buttons/ })).toBeTruthy();
});

it.each([true, false])(
  "picks with the arrows and Enter, and Escape sends the list away (browse: %s)",
  async (browse) => {
    const { field } = renderField(browse);
    await userEvent.click(field);
    await screen.findByRole("option", { name: /Tender Buttons/ });
    await userEvent.keyboard("{Escape}");
    expect(list()).toBeNull();

    await userEvent.type(field, "x");
    await screen.findByRole("option", { name: /Tender Buttons/ });
    await userEvent.keyboard("{ArrowDown}{Enter}");
    expect(list()).toBeNull();
    expect((field as HTMLInputElement).value).toBe("Tender Buttons");
  },
);

it("closes the list when the focus goes elsewhere", async () => {
  const { field } = renderField(false);
  await userEvent.click(field);
  await screen.findByRole("option", { name: /Tender Buttons/ });
  await userEvent.click(screen.getByRole("button", { name: "Elsewhere" }));
  expect(list()).toBeNull();
});
