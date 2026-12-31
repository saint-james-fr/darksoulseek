import type { QueryClient } from "@tanstack/vue-query";
import { ref } from "vue";

import type { MaintenanceRunState } from "./maintenance-page-batch";
import { freshRowState } from "./maintenance-row-progress";

/**
 * What a scan's findings need for as long as the scan itself is kept: a run goes on when the user leaves the page, and
 * what it fixed must still be fixed, and Stop still there, when they come back.
 */
const freshSession = () => {
  const run: MaintenanceRunState = {
    running: ref(false),
    stopRequested: ref(false),
    progress: ref<string>(),
  };
  return { scan: undefined as string | undefined, rows: freshRowState(), run };
};

const sessions = new WeakMap<QueryClient, ReturnType<typeof freshSession>>();

/** Kept beside the query cache that holds the scan. */
export const maintenanceSession = (client: QueryClient) => {
  const session = sessions.get(client) ?? freshSession();
  sessions.set(client, session);
  return session;
};
