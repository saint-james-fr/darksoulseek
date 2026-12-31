import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import { answerQuestions } from "@/app/testing-confirm";
import { mockApp, onboarded, renderApp, row } from "@/app/testing";
import type { ReleaseView } from "@/shared/ipc";

import { a2Pick, clickMenuItem, plannedView, releaseButton, view } from "./release-page-fixtures";

/** Going from one release to another: what was open, asked or pending on the first never acts on the second. */

afterEach(() => {
  vi.restoreAllMocks();
});

const other = (from: ReleaseView): ReleaseView => ({
  ...from,
  release: { ...from.release, id: 8, artist: "Stereolab", title: "Dots and Loops" },
});

const onRelease = (title: string) => screen.findByRole("heading", { level: 1, name: title });

it("shows nothing of the release before while the next one loads", async () => {
  mockApp({
    getSettings: () => onboarded,
    getRelease: ({ releaseId }) =>
      releaseId === 8 ? (new Promise<ReleaseView>(() => undefined)) : view,
  });
  const { router } = await renderApp("/release/7");
  await onRelease("Tender Buttons");

  await router.push("/release/8");

  await waitFor(() => {
    expect(screen.queryByText("Tender Buttons")).toBeNull();
  });
  expect(screen.queryByRole("button", { name: "More actions" })).toBeNull();
});

it.each([
  { how: "that is linked to Discogs", item: "Not the release you meant?", discogsUrl: view.discogsUrl },
  { how: "that is not linked", item: "Enrich with Discogs", discogsUrl: null },
])("closes the Discogs picker of a release $how when another opens", async ({ item, discogsUrl }) => {
  const repickManualRelease = vi.fn(() => 8);
  const applyDiscogsMetadata = vi.fn(() => 3);
  const manual: ReleaseView = {
    ...view,
    discogsUrl,
    release: row({ id: 7, scope: "other", wanted: 2, filed: 1 }),
  };
  mockApp({
    getSettings: () => onboarded,
    getRelease: ({ releaseId }) => (releaseId === 8 ? other(manual) : manual),
    searchDiscogs: () => [
      {
        discogs: 2002,
        artist: "Broadcast",
        title: "Tender Buttons (JP)",
        year: 2005,
        label: null,
        format: null,
        catalogNumber: null,
        thumbUrl: null,
      },
    ],
    repickManualRelease,
    applyDiscogsMetadata,
  });
  const { router } = await renderApp("/release/7");
  await clickMenuItem(item);
  await userEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Search" }));
  await screen.findByText(/Tender Buttons \(JP\)/);

  await router.push("/release/8");
  await onRelease("Dots and Loops");

  expect(screen.queryByText(/Tender Buttons \(JP\)/)).toBeNull();
  expect(repickManualRelease).not.toHaveBeenCalled();
  expect(applyDiscogsMetadata).not.toHaveBeenCalled();
});

it("deletes the files of the release the question named, whatever is on screen when it is answered", async () => {
  let answer: (yes: boolean) => void = () => undefined;
  const deleteReleaseFiles = vi.fn(() => 1);
  mockApp({
    getSettings: () => onboarded,
    getRelease: ({ releaseId }) => (releaseId === 8 ? other(view) : view),
    deleteReleaseFiles,
  });
  const { router } = await renderApp("/release/7");
  await onRelease("Tender Buttons");
  const { confirm } = answerQuestions(true);
  confirm.mockReturnValue(
    new Promise((resolve) => {
      answer = resolve;
    }) as never,
  );
  await clickMenuItem("Delete library files");
  await waitFor(() => {
    expect(confirm.mock.calls[0]?.[0]).toContain("Broadcast — Tender Buttons");
  });

  await router.push("/release/8");
  await onRelease("Dots and Loops");
  answer(true);

  await waitFor(() => {
    expect(deleteReleaseFiles.mock.calls).toEqual([[{ release: 7 }]]);
  });
});

it("leaves a pending download behind with its release", async () => {
  mockApp({
    getSettings: () => onboarded,
    getRelease: ({ releaseId }) => (releaseId === 8 ? other(plannedView) : plannedView),
    downloadPicks: () => null,
  });
  const { router } = await renderApp("/release/7");
  await onRelease("Tender Buttons");
  expect(a2Pick.position).toBe("A2");
  await userEvent.click(releaseButton("Download 1") as HTMLElement);
  expect(releaseButton("Download 1")?.getAttribute("data-busy")).toBe("true");

  await router.push("/release/8");
  await onRelease("Dots and Loops");

  expect(releaseButton("Download 1")?.getAttribute("data-busy")).not.toBe("true");
});
