import { render, screen, waitFor } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import LoginView from "./LoginView.vue";

/** A fetch that answers by path, so the form's first `auth/status` call is covered too. */
const server = (status: "configured" | "fresh") => {
  const calls: { url: string; init: RequestInit }[] = [];
  const fetch = vi.fn((url: string, init: RequestInit = {}) => {
    calls.push({ url, init });
    if (url === "/auth/status") {
      return Promise.resolve(
        new Response(JSON.stringify({ configured: status === "configured", username: "admin" }), {
          status: 200,
        }),
      );
    }
    return Promise.resolve(new Response(null, { status: 204 }));
  });
  vi.stubGlobal("fetch", fetch);
  return calls;
};

afterEach(() => {
  vi.unstubAllGlobals();
});

it("signs in with a name and a password", async () => {
  const calls = server("configured");
  const signedIn = vi.fn();
  render(LoginView, { props: { onSignedIn: signedIn } });

  await userEvent.clear(await screen.findByLabelText("Username"));
  await userEvent.type(screen.getByLabelText("Username"), "admin");
  await userEvent.type(screen.getByLabelText("Password"), "hunter2");
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  const login = calls.find((call) => call.url === "/login");
  expect(login?.init.body).toBe(JSON.stringify({ username: "admin", password: "hunter2" }));
  expect(signedIn).toHaveBeenCalled();
});

it("creates the first account, with confirmation", async () => {
  const calls = server("fresh");
  const signedIn = vi.fn();
  render(LoginView, { props: { onSignedIn: signedIn } });

  expect(await screen.findByText("Create the account for this server.")).toBeTruthy();
  await userEvent.type(screen.getByLabelText("Password"), "long enough");
  await userEvent.type(screen.getByLabelText("Confirm password"), "long enough");
  await userEvent.click(screen.getByRole("button", { name: "Create account" }));

  const registration = calls.find((call) => call.url === "/register");
  expect(registration?.init.body).toBe(JSON.stringify({ username: "admin", password: "long enough" }));
  expect(signedIn).toHaveBeenCalled();
});

it("refuses a confirmation that does not match", async () => {
  const calls = server("fresh");
  const signedIn = vi.fn();
  render(LoginView, { props: { onSignedIn: signedIn } });

  await userEvent.type(await screen.findByLabelText("Password"), "one password");
  await userEvent.type(screen.getByLabelText("Confirm password"), "two password");
  await userEvent.click(screen.getByRole("button", { name: "Create account" }));

  expect(await screen.findByText("The two passwords do not match.")).toBeTruthy();
  expect(calls.some((call) => call.url === "/register")).toBe(false);
  expect(signedIn).not.toHaveBeenCalled();
});

it("says when the name or password is wrong", async () => {
  const calls = server("configured");
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string, init: RequestInit = {}) => {
      calls.push({ url, init });
      if (url === "/auth/status") {
        return Promise.resolve(
          new Response(JSON.stringify({ configured: true, username: "admin" }), { status: 200 }),
        );
      }
      return Promise.resolve(new Response(null, { status: 401 }));
    }),
  );
  render(LoginView);

  await userEvent.type(await screen.findByLabelText("Password"), "nope");
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText("Wrong name or password.")).toBeTruthy();
});

it("says when attempts are throttled", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string) => {
      if (url === "/auth/status") {
        return Promise.resolve(
          new Response(JSON.stringify({ configured: true, username: "admin" }), { status: 200 }),
        );
      }
      return Promise.resolve(new Response(null, { status: 429 }));
    }),
  );
  render(LoginView);

  await userEvent.type(await screen.findByLabelText("Password"), "nope");
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText("Too many attempts. Wait a few minutes.")).toBeTruthy();
});

it("says how to get in on a first start, and never sends an empty password", async () => {
  const calls: string[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string) => {
      calls.push(url);
      return Promise.resolve(
        new Response(JSON.stringify({ configured: true, username: "admin", defaultAccount: true })),
      );
    }),
  );
  render(LoginView);

  expect(await screen.findByText(/First start/)).toBeTruthy();
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByLabelText("Password"));
  });
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText("Enter the password.")).toBeTruthy();
  expect(calls).toEqual(["/auth/status"]);
});

it("says the session ended when that is why the page is here, once", async () => {
  server("configured");
  sessionStorage.setItem("session-ended", "1");
  const first = render(LoginView);
  expect(await screen.findByText("Your session ended. Sign in again.")).toBeTruthy();
  expect(screen.queryByText("Sign in to this server.")).toBeNull();
  first.unmount();

  render(LoginView);
  await screen.findByLabelText("Password");
  expect(screen.queryByText("Your session ended. Sign in again.")).toBeNull();
});

it("says the server is not answering, not what the browser calls it", async () => {
  server("configured");
  render(LoginView);
  await userEvent.type(await screen.findByLabelText("Password"), "hunter2");

  vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText(/The server did not answer/)).toBeTruthy();
});
