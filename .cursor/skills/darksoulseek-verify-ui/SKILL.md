---
name: darksoulseek-verify-ui
description: Run, start, drive, screenshot and test the darksoulseek app locally, end to end. Use before calling any behavior or UI change done, when asked to run or try the app, or to check something in a browser.
---

# Run and verify darksoulseek

Do this without asking: it is sandboxed and needs nothing from the user.

1. **Logic**: `just test <filter>`.
2. **The app**: `just dev up`, then use the feature: `just dev shot <route>`, `just dev api <command>`, a browser tool on
   the printed URL, or a script on `web/e2e/run.ts`. Try a failure too (`just dev mock`).
3. **Behind it**: `just dev sql`, `just dev logs`. Then `just dev down`.
4. **The journeys**: `just e2e`.
5. **How a state looks**, no backend: the audit page, [verify-ui.md](../../../docs/agents/verify-ui.md).

Everything else (real slskd, real Discogs, credentials, what to ask first): [dev-stack.md](../../../docs/agents/dev-stack.md).
No port 3847, no live data dirs.
