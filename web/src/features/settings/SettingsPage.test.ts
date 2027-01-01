import { screen, waitFor, within } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { answerQuestions } from "@/app/testing-confirm";
import { mockApp, onboarded, renderApp, toastRegion } from "@/app/testing";
import type { SettingsDto } from "@/shared/ipc";
import { openInBrowser, pickSavePath } from "@/shared/ipc/native";
vi.mock("@/shared/ipc/native", () => ({
  openInBrowser: vi.fn(),
  pickFolder: vi.fn(),
  pickSavePath: vi.fn(),
}));

it("rewrites filed paths when the library folder path changes on save", async () => {
  const previous = onboarded.folders?.library ?? "/library";
  const next = "/Volumes/Music/library";
  const folders = onboarded.folders ?? {
    downloads: "/music/downloads",
    incomplete: "/music/incomplete",
    library: previous,
  };
  const saveFolders = vi.fn(() => ({
    ...onboarded,
    folders: { ...folders, library: next },
  }));
  const repointLibraryRoot = vi.fn(() => 42);
  mockApp({ getSettings: () => onboarded, saveFolders, repointLibraryRoot });
  await renderApp("/settings?section=folders");

  const library = await screen.findByRole("textbox", { name: "Library" });
  await userEvent.clear(library);
  await userEvent.type(library, next);
  await userEvent.click(screen.getByRole("button", { name: "Save folders" }));

  await waitFor(() => {
    expect(saveFolders).toHaveBeenCalled();
  });
  expect(repointLibraryRoot).toHaveBeenCalledWith({ from: previous, to: next });
  const toast = await toastRegion().findByRole("group", { name: "Folders saved" });
  expect(toast.textContent).toContain("Rewrote 42 filed paths");
  expect(screen.queryByRole("heading", { name: "Library moved?" })).toBeNull();
});

it("offers to rewrite the filed paths again when only the folder was saved", async () => {
  const previous = "/music/library";
  const folders = {
    downloads: "/music/downloads",
    incomplete: "/music/incomplete",
    library: previous,
    shared: null,
  };
  let current = { ...onboarded, folders };
  let works = false;
  const repointLibraryRoot = vi.fn(() => {
    if (!works) {
      throw new Error("the store is busy");
    }
    return 1;
  });
  const saveFolders = vi.fn((args: { folders: typeof folders }) => {
    current = { ...current, folders: args.folders };
    return current;
  });
  mockApp({ getSettings: () => current, saveFolders, repointLibraryRoot } as Parameters<typeof mockApp>[0]);
  await renderApp("/settings?section=folders");

  const library = await screen.findByRole("textbox", { name: "Library" });
  await userEvent.clear(library);
  await userEvent.type(library, "/new/library");
  await userEvent.click(screen.getByRole("button", { name: "Save folders" }));

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("filed paths still point at the old library");
  expect(alert.textContent).toContain("the store is busy");

  // Saving another folder says so beside it: it must not take the way to try again with it.
  const downloads = screen.getByRole("textbox", { name: "Downloads" });
  await userEvent.clear(downloads);
  await userEvent.type(downloads, "/new/downloads");
  await userEvent.click(screen.getByRole("button", { name: "Save folders" }));
  await toastRegion().findByRole("group", { name: "Folders saved" });
  expect(repointLibraryRoot).toHaveBeenCalledTimes(1);

  works = true;
  const refusal = toastRegion().getByRole("alert");
  await userEvent.click(within(refusal).getByRole("button", { name: "Try again" }));
  await toastRegion().findByText(/Rewrote 1 filed path to/);
  expect(repointLibraryRoot).toHaveBeenCalledTimes(2);
  expect(repointLibraryRoot).toHaveBeenLastCalledWith({ from: previous, to: "/new/library" });
  expect(saveFolders).toHaveBeenCalledTimes(2);
});

it("keeps the way to finish a failed rewrite in the page, and follows every move in order", async () => {
  const { folders } = onboarded;
  let current = { ...onboarded, folders: { ...folders, library: "/old" } } as SettingsDto;
  let works = false;
  const repointLibraryRoot = vi.fn(() => {
    if (!works) {
      throw new Error("the store is busy");
    }
    return 5;
  });
  mockApp({
    getSettings: () => current,
    saveFolders: (args) => {
      current = { ...current, folders: args.folders };
      return current;
    },
    repointLibraryRoot,
  });
  const { router } = await renderApp("/settings?section=folders");
  const moveTo = async (path: string) => {
    const library = await screen.findByRole("textbox", { name: "Library" });
    await userEvent.clear(library);
    await userEvent.type(library, path);
    await userEvent.click(screen.getByRole("button", { name: "Save folders" }));
  };
  await moveTo("/new");
  const refusal = await toastRegion().findByRole("alert");
  await userEvent.click(within(refusal).getByRole("button", { name: /Dismiss|Close/ }));

  // Leaving the page and losing the toast does not lose the way back.
  await router.push("/transfers");
  await router.push("/settings?section=folders");
  const zone = within(await screen.findByRole("region", { name: "Folders" }));
  expect(await zone.findByText(/still listed under \/old\./)).toBeTruthy();
  expect(zone.getByRole("button", { name: "Try again" })).toBeTruthy();

  // The files are still listed under the first folder, so the second move starts from there.
  works = true;
  await moveTo("/newer");
  await toastRegion().findByText(/Rewrote 5 filed paths to/);
  expect(repointLibraryRoot.mock.calls).toEqual([
    [{ from: "/old", to: "/new" }],
    [{ from: "/old", to: "/new" }],
    [{ from: "/new", to: "/newer" }],
  ]);
  expect(zone.queryByRole("button", { name: "Try again" })).toBeNull();
});

it("says why the reports were not cleared", async () => {
  vi.spyOn(window, "confirm").mockReturnValue(true);
  mockApp({
    getSettings: () => onboarded,
    listLibraryReports: () => [
      {
        id: "m",
        kind: "maintenance",
        at: 1,
        markdown: "/m.md",
        json: "/m.json",
        markdownBytes: 1,
        jsonBytes: 1,
      },
    ],
    clearLibraryReports: () => {
      throw new Error("permission denied");
    },
  });
  await renderApp("/settings?section=tools");
  await userEvent.click(await screen.findByRole("button", { name: "Clear all" }));

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("Could not clear the reports");
  expect(alert.textContent).toContain("permission denied");
});

it("says why the browser did not open for a token", async () => {
  vi.mocked(openInBrowser).mockRejectedValueOnce(new Error("no default browser"));
  mockApp({ getSettings: () => ({ ...onboarded, discogsConnected: false }) });
  await renderApp("/settings?section=discogs");
  const link = await screen.findByRole<HTMLAnchorElement>("link", { name: "Get a token" });
  expect(link.href).toBe("https://www.discogs.com/settings/developers");
  await userEvent.click(link);
  expect(openInBrowser).toHaveBeenCalledWith("https://www.discogs.com/settings/developers");

  const alert = await toastRegion().findByRole("alert");
  expect(alert.textContent).toContain("The browser did not open");
  expect(alert.textContent).toContain("no default browser");
});

it("offers one section at a time from a vertical subnav, with Advanced marked off", async () => {
  mockApp({ getSettings: () => onboarded });
  await renderApp("/settings");

  const nav = await screen.findByRole("navigation", { name: "Settings sections" });
  const items = within(nav).getAllByRole("button");

  // The draft's order (docs/research/drafts/07-settings.html): what the app is connected to, the collection, how hard
  // it tries, what counts as good, where files go, then the two that can break things under `Advanced`.
  expect(items.map((item) => item.textContent.trim())).toEqual([
    "Connections",
    "Discogs",
    "Soulseek",
    "Hunting rules",
    "Quality",
    "Folders",
    "Scan reports",
    "Jobs",
    "Diagnostics",
    "Danger zone",
  ]);
  expect(within(nav).getByText("Advanced")).toBeTruthy();
  expect(items[0]?.getAttribute("aria-current")).toBe("page");

  // One section visible, not a stack: the whole point compared with the reference's wrapped tab rows.
  const settings = screen.getByRole("region", { name: "Settings" });
  await within(settings).findByRole("region", { name: "Connections" });
  expect(within(settings).getAllByRole("heading", { level: 2 })).toHaveLength(1);

  const qualityTab = within(nav).getByRole("button", { name: "Quality" });
  await userEvent.click(qualityTab);
  expect(await screen.findByRole("region", { name: "Quality" })).toBeTruthy();
  expect(within(settings).queryByRole("region", { name: "Connections" })).toBeNull();
});

it("puts Diagnostics inside settings rather than in the rail", async () => {
  mockApp({ getSettings: () => onboarded });
  const { router } = await renderApp("/settings?section=diagnostics");

  // The address the old rail link used still lands on the section, so a bookmark is not a dead end.
  expect(await screen.findByRole("region", { name: "Diagnostics" })).toBeTruthy();
  const nav = screen.getByRole("navigation", { name: "Settings sections" });
  expect(within(nav).getByRole("button", { name: "Diagnostics" }).getAttribute("aria-current")).toBe("page");
  expect(router.currentRoute.value.name).toBe("settings");
});

it("keeps quality apart from the automation switches", async () => {
  mockApp({ getSettings: () => onboarded });
  const { router } = await renderApp("/settings?section=quality");

  const quality = await screen.findByRole("region", { name: "Quality" });
  expect(within(quality).getByRole("combobox", { name: "Lowest quality to download" })).toBeTruthy();
  // A stage switch is a hunting rule, not a quality setting: the two sections the draft keeps apart stay apart.
  expect(within(quality).queryByRole("switch")).toBeNull();

  await router.push("/settings?section=hunting");
  const hunting = await screen.findByRole("region", { name: "Hunting rules" });
  expect(within(hunting).getByRole("switch", { name: /Download the best match/ })).toBeTruthy();
  // Auto search lives on the Auto page now, so it is not one of the hunting rules.
  expect(within(hunting).queryByRole("switch", { name: /Search for wanted releases/ })).toBeNull();
});

it("links to Maintenance for scans and bulk apply", async () => {
  mockApp({ getSettings: () => onboarded });
  await renderApp("/settings?section=tools");

  const open = await screen.findByRole("link", { name: /Open Maintenance/i });
  expect(open.getAttribute("href")).toContain("maintenance");
});

it("lists past maintenance reports, saves one where the user chooses, and clears them all", async () => {
  const listLibraryReports = vi.fn(() => [
    {
      id: "maintenance-1798761600000",
      kind: "maintenance",
      at: 1798761600000,
      markdown: "/data/reports/maintenance-1798761600000.md",
      json: "/data/reports/maintenance-1798761600000.json",
      markdownBytes: 12_000,
      jsonBytes: 34_000,
    },
    {
      id: "health-1798765200000",
      kind: "health",
      at: 1798765200000,
      markdown: "/data/reports/health-1798765200000.md",
      json: "/data/reports/health-1798765200000.json",
      markdownBytes: 2_000,
      jsonBytes: 5_000,
    },
  ]);
  const saveReportCopy = vi.fn(() => "/Users/me/report.md");
  const clearLibraryReports = vi.fn(() => 1);
  vi.mocked(pickSavePath).mockResolvedValue("/Users/me/report.md");
  mockApp({ getSettings: () => onboarded, listLibraryReports, saveReportCopy, clearLibraryReports });
  await renderApp("/settings?section=tools");

  expect(await screen.findByText(/12 KB markdown · 33 KB JSON/)).toBeTruthy();
  expect(screen.getByText(/Maintenance ·/)).toBeTruthy();
  expect(screen.queryByText(/Health ·/)).toBeNull();

  await userEvent.click(await screen.findByRole("button", { name: "Markdown" }));
  expect(saveReportCopy).toHaveBeenCalledWith({
    id: "maintenance-1798761600000",
    format: "md",
    destination: "/Users/me/report.md",
  });
  const saved = await toastRegion().findByRole("group", { name: "Report saved" });
  expect(saved.textContent).toContain("/Users/me/report.md");

  const { confirm, asked } = answerQuestions(false);
  const clearAll = screen.getByRole("button", { name: "Clear all" });
  expect(clearAll.getAttribute("data-variant")).toBe("danger");
  await userEvent.click(clearAll);
  expect(await asked()).toContain("Delete 1 maintenance report?");
  expect(clearLibraryReports).not.toHaveBeenCalled();

  confirm.mockReturnValue(true);
  await userEvent.click(clearAll);
  await waitFor(() => {
    expect(clearLibraryReports).toHaveBeenCalled();
  });
  expect(await toastRegion().findByRole("group", { name: "Cleared 1 report" })).toBeTruthy();
});

it("points at the user's own slskd for shares, and keeps the stored folder", async () => {
  const folders = {
    downloads: "/music/downloads",
    incomplete: "/music/incomplete",
    library: "/music/library",
    shared: "/music/shared",
  };
  const settings = { ...onboarded, folders, engine: { kind: "external" as const, url: "http://nas:5030/" } };
  const saveFolders = vi.fn(() => settings);
  mockApp({ getSettings: () => settings, saveFolders });
  await renderApp("/settings?section=folders");

  expect(await screen.findByText(/Your own slskd decides what it shares/)).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Shared folder" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Save folders" }));

  await waitFor(() => {
    expect(saveFolders).toHaveBeenCalledWith({ folders });
  });
});

it("saves at once that another app manages the albums, and drops the scan that reported them", async () => {
  let current = onboarded;
  const saveLibraryHandoff = vi.fn(({ on }: { on: boolean }) => {
    current = { ...current, libraryHandoff: on };
    return current;
  });
  mockApp({ getSettings: () => current, saveLibraryHandoff });
  const { queryClient } = await renderApp("/settings?section=folders");
  queryClient.setQueryData(["library-maintenance", null], { jsonPath: "/old.json" });

  const handoff = await screen.findByRole<HTMLInputElement>("switch", {
    name: "Another app manages my albums",
  });
  expect(handoff.checked).toBe(false);
  const warning = document.getElementById(handoff.getAttribute("aria-describedby") ?? "");
  expect(warning?.textContent).toContain("connect it before you turn this on");
  await userEvent.click(handoff);

  await waitFor(() => {
    expect(saveLibraryHandoff).toHaveBeenCalledWith({ on: true });
  });
  await waitFor(() => {
    expect(queryClient.getQueryData(["library-maintenance", null])).toBeUndefined();
  });
  expect(handoff.checked).toBe(true);
});

it("puts the switch back and says why when it could not be saved", async () => {
  mockApp({
    getSettings: () => onboarded,
    saveLibraryHandoff: () => {
      throw new Error("the store is busy");
    },
  });
  await renderApp("/settings?section=folders");

  const handoff = await screen.findByRole<HTMLInputElement>("switch", {
    name: "Another app manages my albums",
  });
  await userEvent.click(handoff);

  expect((await toastRegion().findByRole("alert")).textContent).toContain("the store is busy");
  await waitFor(() => {
    expect(handoff.checked).toBe(false);
  });
});
