/**
 * The three account screens only a browser build shows, for the audit harness. `main.ts` mounts the first two in place
 * of the app, and Settings hides the third inside a shell, so none of them has a route the harness could open.
 *
 * `#/login` signs in; `?audit-login=first`, `=new` and `=ended` are the first start, the sign-up form and an ended
 * session. `#/account` is the first-start setup and `#/profile` is Settings → Profile. What is typed picks the answer:
 * `throttled` and `down` as a password fail that way, `wrong` is refused, and the account's current password is `admin`.
 */
import { VueQueryPlugin } from "@tanstack/vue-query";
import { createApp, h } from "vue";

import AccountSetupView from "@/app/AccountSetupView.vue";
import LoginView from "@/app/LoginView.vue";
import { createQueryClient } from "@/app/queries";
import ProfileSection from "@/shared/settings/ProfileSection.vue";

const PAGES = ["login", "account", "profile"] as const;
const guestPage = () => PAGES.find((page) => location.hash.split("?")[0] === `#/${page}`);

const leaveTo = (hash: string) => {
  location.hash = hash;
  location.reload();
};

type Credentials = { password?: string; currentPassword?: string };

const answer = (path: string, body: Credentials): Response => {
  const typed = body.currentPassword ?? body.password;
  if (typed === "down") {
    throw new TypeError("Failed to fetch");
  }
  if (path === "/auth/status") {
    const variant = /audit-login=(\w+)/.exec(location.hash)?.[1];
    return Response.json({
      configured: variant !== "new",
      username: "admin",
      defaultAccount: variant === "first",
    });
  }
  if (path === "/api/change_credentials" && typed !== "admin") {
    return Response.json({ code: "wrong_password" }, { status: 403 });
  }
  const refusal = { wrong: 401, throttled: 429 }[typed ?? ""];
  return new Response(null, { status: refusal ?? 204 });
};

const screen = (page: "login" | "account" | "profile") => {
  switch (page) {
    case "login":
      return () =>
        h(LoginView, {
          onSignedIn: () => {
            leaveTo("#/library");
          },
        });
    case "account":
      return () =>
        h(AccountSetupView, {
          onDone: () => {
            leaveTo("#/library");
          },
        });
    case "profile":
      return () => h("main", { style: "max-width: 48rem; padding: var(--space-xl)" }, h(ProfileSection));
  }
};

/** Mounts the account screen the address names, if it names one. */
export const mountAuthPage = (): boolean => {
  const page = guestPage();
  window.addEventListener("hashchange", () => {
    if (guestPage() !== page) {
      location.reload();
    }
  });
  if (page === undefined) {
    return false;
  }
  window.fetch = (input, init) => {
    const path = input instanceof Request ? input.url : String(input);
    if (path === "/api/logout") {
      location.hash = "#/login";
    }
    const body = (typeof init?.body === "string" ? JSON.parse(init.body) : {}) as Credentials;
    return new Promise((resolve) => {
      resolve(answer(path, body));
    });
  };
  if (location.hash.includes("audit-login=ended")) {
    sessionStorage.setItem("session-ended", "1");
  }
  createApp({ render: screen(page) })
    .use(VueQueryPlugin, { queryClient: createQueryClient() })
    .mount("#app");
  return true;
};
