import { render, screen, waitFor } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";

import LoginView from "./LoginView.vue";

/** A fetch that answers by path, so the form's first `auth/status` call is covered too. */
const server = () => {
  const calls: { url: string; init: RequestInit }[] = [];
  const fetch = vi.fn((url: string, init: RequestInit = {}) => {
    calls.push({ url, init });
    if (url === "/auth/status") {
      return Promise.resolve(
        new Response(JSON.stringify({ username: "admin", defaultAccount: false }), {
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
  const calls = server();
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

it("says when the name or password is wrong", async () => {
  const calls = server();
  vi.stubGlobal(
    "fetch",
    vi.fn((url: string, init: RequestInit = {}) => {
      calls.push({ url, init });
      if (url === "/auth/status") {
        return Promise.resolve(
          new Response(JSON.stringify({ username: "admin", defaultAccount: false }), { status: 200 }),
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
          new Response(JSON.stringify({ username: "admin", defaultAccount: false }), { status: 200 }),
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
      return Promise.resolve(new Response(JSON.stringify({ username: "admin", defaultAccount: true })));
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
  server();
  sessionStorage.setItem("session-ended", "1");
  const first = render(LoginView);
  expect(await screen.findByText("Your session ended. Sign in again.")).toBeTruthy();
  expect(screen.queryByText("Sign in to this server.")).toBeNull();
  first.unmount();

  render(LoginView);
  await screen.findByLabelText("Password");
  expect(screen.queryByText("Your session ended. Sign in again.")).toBeNull();
});

it("still offers to sign in, and says why it cannot, when the account on the server is damaged", async () => {
  const message = "the account on this server cannot be read; its log says why";
  const fetch = vi.fn(() =>
    Promise.resolve(new Response(JSON.stringify({ code: "internal", message }), { status: 500 })),
  );
  vi.stubGlobal("fetch", fetch);
  render(LoginView);

  await userEvent.type(await screen.findByLabelText("Password"), "hunter2");
  expect(screen.queryByRole("button", { name: "Create account" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText(message)).toBeTruthy();
});

it("says the server is not answering, not what the browser calls it", async () => {
  server();
  render(LoginView);
  await userEvent.type(await screen.findByLabelText("Password"), "hunter2");

  vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
  await userEvent.click(screen.getByRole("button", { name: "Sign in" }));

  expect(await screen.findByText(/The server did not answer/)).toBeTruthy();
});
