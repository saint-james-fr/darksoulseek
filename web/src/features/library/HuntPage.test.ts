import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { releaseKeys } from "@/app/queries";
import { events, type LibraryPage } from "@/shared/ipc";
import { mockApp, onboarded, page, renderApp, toastRegion, row } from "@/app/testing";

it("lists the three hunt states", async () => {
  mockApp({
    getSettings: () => onboarded,
    listReleases: () => {
      return {
        ...page([row({ id: 1, status: "hunting", hunting: true })], 2),
        facets: {
          ...page([row()]).facets,
          statuses: [
            { value: "hunting", count: 1 },
            { value: "candidates_found", count: 1 },
          ],
        },
      };
    },
  });
  const { router } = await renderApp("/hunts/hunting");

  expect(await screen.findByRole("heading", { name: "Active hunts" })).toBeTruthy();
  await screen.findByRole("link", { name: /Tender Buttons/ });
  const tabs = within(screen.getByRole("navigation", { name: "Hunt state" }));
  expect(tabs.getByRole("link", { name: /Hunting/ })).toBeTruthy();
  expect(tabs.getByRole("link", { name: /Sources found/ })).toBeTruthy();
  expect(tabs.getByRole("link", { name: /All green/ })).toBeTruthy();
  expect(tabs.queryByRole("link", { name: /Never hunted/ })).toBeNull();
  await userEvent.click(tabs.getByRole("link", { name: /Sources found/ }));
  await waitFor(() => {
    expect(router.currentRoute.value.params.status).toBe("candidates_found");
  });
});

it("lands on sources found, so the page opens on results", async () => {
  mockApp({ getSettings: () => onboarded, listReleases: () => page([], 0) });
  await renderApp("/hunts");

  expect(await screen.findByRole("heading", { name: "Active hunts" })).toBeTruthy();
  const tabs = within(screen.getByRole("navigation", { name: "Hunt state" }));
  expect(tabs.getByRole("link", { name: /Sources found/ }).getAttribute("aria-current")).toBe("page");
  expect(await screen.findByRole("heading", { name: "No sources waiting" })).toBeTruthy();
  // No rows, so nothing for a density to change.
  expect(screen.queryByRole("radiogroup", { name: "Row density" })).toBeNull();
});

it("says where a never-hunted release stays", async () => {
  mockApp({ getSettings: () => onboarded, listReleases: () => page([], 0) });
  await renderApp("/hunts/hunting");

  expect(await screen.findByText(/Never hunted and Skipped releases stay in the Library/)).toBeTruthy();
});

it("puts the all-green candidates under the second tab, one hover-click from a download", async () => {
  const downloadBest = vi.fn(() => null);
  const candidates = page([
    row({
      id: 1,
      title: "Tender Buttons",
      status: "candidates_found",
      progress: { filed: 1, found: 4, downloading: 0, remaining: 0, unwanted: 0 },
    }),
    row({
      id: 2,
      title: "Haha Sound",
      status: "candidates_found",
      progress: { filed: 0, found: 3, downloading: 0, remaining: 1, unwanted: 0 },
    }),
  ]);
  mockApp({
    getSettings: () => onboarded,
    listReleases: ({ request }) =>
      request.status === "candidates_found"
        ? {
            ...candidates,
            facets: {
              ...candidates.facets,
              statuses: [
                { value: "candidates_found", count: 2 },
                { value: "hunting", count: 1 },
              ],
            },
          }
        : page([row({ id: 3, title: "The Noise Made by People", status: "hunting", hunting: true })]),
    downloadBest,
  });
  await renderApp("/hunts/all_green");

  // Only the release whose bar is entirely green is here; the one with a track still to find stays in Sources found.
  expect(await screen.findByRole("link", { name: /Tender Buttons/ })).toBeTruthy();
  expect(screen.queryByRole("link", { name: /Haha Sound/ })).toBeNull();

  const tabs = within(screen.getByRole("navigation", { name: "Hunt state" })).getAllByRole("link");
  expect(tabs.map((tab) => tab.textContent.replace(/\s+/g, ""))).toEqual([
    "Sourcesfound2",
    "Allgreen1",
    "Hunting1",
  ]);

  // The row's Download appears on hover; the button is the end-of-row verb.
  await userEvent.click(screen.getByRole("button", { name: "Download" }));
  expect(downloadBest).toHaveBeenCalledWith({ releaseId: 1 });
});

it("acknowledges a download before the command answers, and puts the row back when it fails", async () => {
  let fail: (error: unknown) => void = () => undefined;
  const answer = new Promise<null>((_, reject) => {
    fail = reject;
  });
  const candidates = page([
    row({
      id: 1,
      title: "Tender Buttons",
      status: "candidates_found",
      progress: { filed: 1, found: 4, downloading: 0, remaining: 0, unwanted: 0 },
    }),
  ]);
  mockApp({
    getSettings: () => onboarded,
    listReleases: () => candidates,
    downloadBest: () => answer,
  });
  const { queryClient } = await renderApp("/hunts/all_green");

  const button = await screen.findByRole("button", { name: "Download" });
  await userEvent.click(button);

  // The click lands in the cache before the command answers: Downloading, no action, still where the user clicked.
  const cached = queryClient
    .getQueriesData<LibraryPage>({ queryKey: releaseKeys.lists() })
    .flatMap(([, list]) => list?.rows ?? [])
    .find((entry) => entry.id === 1);
  expect(cached?.status).toBe("transferring");
  expect(cached?.progress).toEqual({
    filed: 1,
    found: 0,
    downloading: 4,
    remaining: 0,
    unwanted: 0,
  });
  expect(screen.getByRole("button", { name: "Download" })).toHaveProperty("disabled", true);
  expect(screen.getByRole("link", { name: /Tender Buttons/ })).toBeTruthy();
  const rowElement = screen.getByRole("link", { name: /Tender Buttons/ }).closest("li");
  expect(rowElement?.querySelector(".state-line")?.textContent).toContain("Downloading");

  fail(new Error("No source is holding that album any more."));

  const refusal = await toastRegion().findByRole("alert");
  expect(refusal.textContent).toContain("Could not download Broadcast — Tender Buttons");
  expect(refusal.textContent).toContain("No source is holding that album any more.");
  expect(await screen.findByRole("button", { name: "Download" })).toBeTruthy();
});

it("keeps the optimistic row when a list read started before the click lands after it", async () => {
  let finishRead: (value: LibraryPage) => void = () => undefined;
  const staleRead = new Promise<LibraryPage>((resolve) => {
    finishRead = resolve;
  });
  const candidates = page([
    row({
      id: 1,
      title: "Tender Buttons",
      status: "candidates_found",
      progress: { filed: 1, found: 4, downloading: 0, remaining: 0, unwanted: 0 },
    }),
  ]);
  let candidateReads = 0;
  mockApp({
    getSettings: () => onboarded,
    listReleases: ({ request }) => {
      if (request.limit === 0) {
        return page([], 0);
      }
      candidateReads += 1;
      return candidateReads === 1 ? candidates : staleRead;
    },
    downloadBest: () => null,
  });
  const { queryClient } = await renderApp("/hunts/all_green");
  await screen.findByRole("button", { name: "Download" });

  // A notice starts a list read; the user clicks while that read is in flight.
  await events.notice.emit({ kind: "release_changed", release: 1 });
  await waitFor(() => {
    expect(candidateReads).toBe(2);
  });
  await userEvent.click(screen.getByRole("button", { name: "Download" }));

  // The pre-click read lands with the old page. It must not put the Download button back.
  finishRead(candidates);
  await waitFor(() => {
    expect(screen.getByRole("button", { name: "Download" })).toHaveProperty("disabled", true);
  });
  const cached = queryClient
    .getQueriesData<LibraryPage>({ queryKey: releaseKeys.lists() })
    .flatMap(([, list]) => list?.rows ?? [])
    .find((entry) => entry.id === 1);
  expect(cached?.status).toBe("transferring");
});

it("downloads every ticked release from sources found", async () => {
  const downloadBest = vi.fn(() => null);
  mockApp({
    getSettings: () => onboarded,
    listReleases: () =>
      page([
        row({ id: 1, title: "Tender Buttons", status: "candidates_found" }),
        row({ id: 2, title: "Haha Sound", status: "candidates_found" }),
      ]),
    downloadBest,
  });
  await renderApp("/hunts/candidates_found");

  await userEvent.click(await screen.findByRole("checkbox", { name: "Select every row" }));
  await userEvent.click(screen.getByRole("button", { name: "Download selected" }));

  await waitFor(() => {
    expect(downloadBest.mock.calls).toEqual([[{ releaseId: 1 }], [{ releaseId: 2 }]]);
  });
  expect(await toastRegion().findByText("2 downloads started")).toBeTruthy();
});

it("stops every ticked hunt, and forgets the ticks on another tab", async () => {
  const stopHunt = vi.fn(() => null);
  mockApp({
    getSettings: () => onboarded,
    listReleases: () => page([row({ id: 3, status: "hunting", hunting: true })]),
    stopHunt,
  });
  await renderApp("/hunts/hunting");

  await userEvent.click(await screen.findByRole("checkbox", { name: /^Select Broadcast/ }));
  await userEvent.click(screen.getByRole("button", { name: "Stop selected" }));
  await waitFor(() => {
    expect(stopHunt).toHaveBeenCalledWith({ releaseId: 3 });
  });

  await userEvent.click(screen.getByRole("checkbox", { name: /^Select Broadcast/ }));
  const tabs = within(screen.getByRole("navigation", { name: "Hunt state" }));
  await userEvent.click(tabs.getByRole("link", { name: /Sources found/ }));

  await waitFor(() => {
    expect(screen.queryByRole("toolbar", { name: "Selection" })).toBeNull();
  });
});

it("toggles the row density from the page header and keeps the scope and state in compact", async () => {
  mockApp({
    getSettings: () => onboarded,
    listReleases: () => page([row({ id: 3, status: "hunting", hunting: true, scope: "wantlist" })]),
  });
  await renderApp("/hunts/hunting");

  await screen.findByRole("link", { name: /Tender Buttons/ });
  await userEvent.click(screen.getByRole("radio", { name: "Compact" }));

  const listRow = screen.getByRole("link", { name: /Tender Buttons/ }).closest(".list-row");
  expect(listRow?.getAttribute("data-density")).toBe("compact");
  expect(listRow?.textContent).toContain("Hunting");
  expect(listRow?.textContent).toContain("Wantlist");
  expect(within(listRow as HTMLElement).getByRole("img")).toBeTruthy();
  expect(localStorage.getItem("darksoulseek.list_density")).toBe("compact");
});
