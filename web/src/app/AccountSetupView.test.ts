import { render, screen, waitFor } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import AccountSetupView from "./AccountSetupView.vue";

/** A fetch that records the one call this screen makes and answers with the status the test wants. */
const server = (status: number, body: object | null = null) => {
  const calls: { url: string; init: RequestInit }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string, init: RequestInit = {}) => {
      calls.push({ url, init });
      return Promise.resolve(new Response(body && JSON.stringify(body), { status }));
    }),
  );
  return calls;
};

afterEach(() => {
  vi.unstubAllGlobals();
  sessionStorage.clear();
});

const fill = async () => {
  await userEvent.type(await screen.findByLabelText("Current password"), "admin");
  await userEvent.type(screen.getByLabelText("Your username"), "maxence");
  await userEvent.type(screen.getByLabelText("New password"), "hunter2hunter2");
  await userEvent.type(screen.getByLabelText("Confirm password"), "hunter2hunter2");
};

it("replaces the bootstrap account and reports that the app can load", async () => {
  const calls = server(204);
  const done = vi.fn();
  render(AccountSetupView, { props: { onDone: done } });

  await fill();
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));

  const change = calls.find((call) => call.url === "/api/change_credentials");
  expect(change?.init.body).toBe(
    JSON.stringify({ currentPassword: "admin", username: "maxence", password: "hunter2hunter2" }),
  );
  expect(done).toHaveBeenCalled();
});

it("refuses a confirmation that does not match without calling the daemon", async () => {
  const calls = server(204);
  render(AccountSetupView);

  await userEvent.type(await screen.findByLabelText("Current password"), "admin");
  await userEvent.type(screen.getByLabelText("Your username"), "maxence");
  await userEvent.type(screen.getByLabelText("New password"), "one password");
  await userEvent.type(screen.getByLabelText("Confirm password"), "two password");
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));

  expect(await screen.findByText("The two passwords do not match.")).toBeTruthy();
  expect(calls.some((call) => call.url === "/api/change_credentials")).toBe(false);
});

it("says when the current password is wrong", async () => {
  server(403, { code: "wrong_password", message: "the current password is wrong" });
  render(AccountSetupView);

  await fill();
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));

  expect(await screen.findByText("The current password is wrong.")).toBeTruthy();
  expect(screen.getByLabelText("Current password").getAttribute("aria-invalid")).toBe("true");
  expect(screen.getByLabelText("New password").getAttribute("aria-invalid")).toBeNull();
});

it("goes back to signing in when the session ended, instead of blaming the password", async () => {
  server(401);
  const reload = vi.fn();
  vi.stubGlobal("location", { reload });
  render(AccountSetupView);

  await fill();
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));

  await waitFor(() => {
    expect(reload).toHaveBeenCalled();
  });
  expect(sessionStorage.getItem("session-ended")).toBe("1");
  expect(screen.queryByText("The current password is wrong.")).toBeNull();
});

it("refuses the default password again before asking the server", async () => {
  const calls = server(204);
  render(AccountSetupView);

  await userEvent.type(await screen.findByLabelText("Current password"), "admin");
  await userEvent.type(screen.getByLabelText("Your username"), "admin");
  await userEvent.type(screen.getByLabelText("New password"), "admin");
  await userEvent.type(screen.getByLabelText("Confirm password"), "admin");
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));

  expect(await screen.findByText("Use at least 8 characters.")).toBeTruthy();
  expect(calls).toEqual([]);
});
