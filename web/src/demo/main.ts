/**
 * The public demo: the app's own screens over a made-up collection, as a static page. Nothing leaves the browser.
 * `yarn build:demo` writes it to dist/demo; `yarn dev` serves it at /demo.html.
 */
import { VueQueryPlugin } from "@tanstack/vue-query";
import { createApp } from "vue";
import { createWebHashHistory } from "vue-router";

import App from "@/app/App.vue";
import { bridgeNotices } from "@/app/notices";
import { createQueryClient } from "@/app/queries";
import { createAppRouter } from "@/app/router";
import { mockCommands } from "@/shared/ipc/testing";
import "@/shared/ui/tokens.css";

import packageJson from "../../package.json";
import { demoCommands } from "./commands";
import DemoNote from "./DemoNote.vue";
import { begin } from "./world";

mockCommands(demoCommands(packageJson.version));

type Invoke = (command: string, args?: unknown, options?: unknown) => Promise<unknown>;
const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
const answer = internals.invoke;

/** The real channel carries JSON, so neither side ever holds the other's objects. */
const asJson = (value: unknown): unknown =>
  value === undefined ? undefined : (JSON.parse(JSON.stringify(value)) as unknown);

/** Links open in a tab, and anything the demo has no answer for says so where the app shows errors. */
internals.invoke = async (command, args, options) => {
  if (command === "plugin:opener|open_url") {
    window.open((args as { url: string }).url, "_blank", "noopener");
    return null;
  }
  try {
    return asJson(await answer(command, asJson(args), options));
  } catch (failure) {
    if (failure instanceof Error && failure.message.startsWith("No mock handler")) {
      const refusal = { code: "unavailable", message: "The demo stops here. The real app does this." };
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- the shape a Tauri command rejects with
      throw refusal;
    }
    throw failure;
  }
};

const queryClient = createQueryClient();
const router = createAppRouter(queryClient, createWebHashHistory());
await bridgeNotices(queryClient, router);
createApp(App).use(VueQueryPlugin, { queryClient }).use(router).mount("#app");
createApp(DemoNote).mount(document.body.appendChild(document.createElement("div")));
begin();

// The site's cookie-free counter, on the site only.
if (window.location.hostname === "darksoulseek.maxencerobinet.fr" && !navigator.webdriver) {
  const view = new URLSearchParams({ p: "/demo/", r: document.referrer, s: String(window.screen.width) });
  navigator.sendBeacon(`/stats/count?${view.toString()}`);
}
