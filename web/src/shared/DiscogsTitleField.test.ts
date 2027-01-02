import { VueQueryPlugin } from "@tanstack/vue-query";
import { render, screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { defineComponent, ref } from "vue";

import type { CatalogDto, MatchDto } from "@/shared/ipc";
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
  const fetchDiscogsRelease = vi.fn<() => CatalogDto | Promise<CatalogDto>>(() => ({ ...hit, tracks: [] }));
  mockCommands({ searchDiscogs, fetchDiscogsRelease });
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
      <output data-testid="picked">{{ picked?.discogs }}</output>
      <button type="button">Elsewhere</button>
    </div>`,
  });
  render(Page, { global: { plugins: [VueQueryPlugin] } });
  return {
    searchDiscogs,
    fetchDiscogsRelease,
    field: screen.getByRole("textbox", { name: "Release title" }),
  };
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

const LINK = "https://www.discogs.com/fr/release/2001-Broadcast-Tender-Buttons";

it.each([true, false])(
  "picks the release a pasted link names, without a search (browse: %s)",
  async (browse) => {
    const { searchDiscogs, fetchDiscogsRelease, field } = renderField(browse);
    await vi.waitFor(() => {
      expect(searchDiscogs).toHaveBeenCalled();
    });
    searchDiscogs.mockClear();

    await userEvent.clear(field);
    await userEvent.click(field);
    await userEvent.paste(LINK);

    await vi.waitFor(() => {
      expect((field as HTMLInputElement).value).toBe("Tender Buttons");
    });
    expect(fetchDiscogsRelease).toHaveBeenCalledExactlyOnceWith({ discogsRelease: 2001 });
    expect(screen.getByTestId("picked").textContent).toBe("2001");
    expect(searchDiscogs).not.toHaveBeenCalledWith(
      expect.objectContaining({ query: expect.stringContaining("discogs.com") as string }),
    );
  },
);

it("says why a pasted link could not be fetched, until the text changes", async () => {
  const { fetchDiscogsRelease, field } = renderField(false);
  fetchDiscogsRelease.mockRejectedValue({ code: "invalid", message: "Connect Discogs in Settings first" });
  await userEvent.clear(field);
  await userEvent.paste(LINK);

  expect((await screen.findByRole("alert")).textContent).toBe("Connect Discogs in Settings first");
  expect(screen.getByTestId("picked").textContent).toBe("");

  await userEvent.clear(field);
  expect(screen.queryByRole("alert")).toBeNull();
});

it("drops the release of a link that was edited before Discogs answered", async () => {
  const { fetchDiscogsRelease, field } = renderField(false);
  let answer: (release: CatalogDto) => void = () => undefined;
  fetchDiscogsRelease.mockReturnValue(new Promise((resolve) => (answer = resolve)));
  await userEvent.clear(field);
  await userEvent.paste(LINK);
  await vi.waitFor(() => {
    expect(fetchDiscogsRelease).toHaveBeenCalled();
  });

  await userEvent.clear(field);
  await userEvent.type(field, "Haha");
  answer({ ...hit, tracks: [] });
  await screen.findByRole("option", { name: /Tender Buttons/ });

  expect((field as HTMLInputElement).value).toBe("Haha");
  expect(screen.getByTestId("picked").textContent).toBe("");
});

it("never takes the answer to the words, or to the link, that was in the field before", async () => {
  const { searchDiscogs, fetchDiscogsRelease, field } = renderField(false);
  searchDiscogs.mockReturnValue([{ ...hit, discogs: 1, title: "First hit" }]);
  await userEvent.click(field);
  await userEvent.type(field, "x");
  await screen.findByRole("option", { name: /First hit/ });

  for (const discogs of [2002, 2003]) {
    fetchDiscogsRelease.mockReturnValue({ ...hit, discogs, title: `Release ${String(discogs)}`, tracks: [] });
    await userEvent.tripleClick(field);
    await userEvent.paste(`https://www.discogs.com/release/${String(discogs)}`);
    await vi.waitFor(() => {
      expect((field as HTMLInputElement).value).not.toContain("discogs.com");
    });
    expect((field as HTMLInputElement).value).toBe(`Release ${String(discogs)}`);
    expect(screen.getByTestId("picked").textContent).toBe(String(discogs));
  }
});
