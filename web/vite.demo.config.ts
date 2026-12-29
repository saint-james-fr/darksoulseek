import { fileURLToPath } from "node:url";

import { mergeConfig } from "vitest/config";

import app from "./vite.config";

/** The public demo: the same UI over `src/demo`, as static files that work from any folder. */
export default mergeConfig(app, {
  base: "./",
  build: {
    outDir: "dist/demo",
    rolldownOptions: { input: fileURLToPath(new URL("./demo.html", import.meta.url)) },
  },
});
