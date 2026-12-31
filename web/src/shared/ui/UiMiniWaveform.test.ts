import { render, screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import UiMiniWaveform from "./UiMiniWaveform.vue";
import UiToastHost from "./UiToastHost.vue";

const play = vi.spyOn(HTMLMediaElement.prototype, "play");
const pause = vi.spyOn(HTMLMediaElement.prototype, "pause").mockReturnValue();

beforeEach(() => {
  play.mockReset();
  pause.mockClear();
  render(UiToastHost);
  render(UiMiniWaveform, { props: { src: "/audio/07.flac", label: "07.flac" } });
});

it("plays, then pauses", async () => {
  play.mockResolvedValue();
  await userEvent.click(screen.getByRole("button", { name: "Play 07.flac" }));
  await userEvent.click(await screen.findByRole("button", { name: "Pause 07.flac" }));
  expect(pause).toHaveBeenCalled();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("says so when the file cannot be played", async () => {
  play.mockRejectedValue(new DOMException("no supported source", "NotSupportedError"));
  await userEvent.click(screen.getByRole("button", { name: "Play 07.flac" }));
  expect((await screen.findByRole("alert")).textContent).toContain("Could not play 07.flac");
  expect(screen.getByRole("button", { name: "Play 07.flac" })).toBeTruthy();
});

it("stays quiet when the sound was stopped before it started", async () => {
  play.mockRejectedValue(new DOMException("interrupted by pause", "AbortError"));
  await userEvent.click(screen.getByRole("button", { name: "Play 07.flac" }));
  expect(play).toHaveBeenCalled();
  expect(screen.queryByRole("alert")).toBeNull();
});
