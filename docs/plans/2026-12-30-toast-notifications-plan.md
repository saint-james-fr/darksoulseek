# One toast system for action results

**Status:** implemented (2026-12-30)
**Issue:** [#170](https://github.com/saint-james-fr/darksoulseek/issues/170) (audit, library comparison and migration table live there)
**Branch:** `feat/toast-notifications` · **Base:** `develop`

## Rule

A toast says how an action ended. A field to correct, a page that could not load, running work and ongoing conditions
stay in the page. The table is in `docs/design-system.md` under "Feedback".

## Pieces

| Piece                   | Where                                                                              |
| ----------------------- | ---------------------------------------------------------------------------------- |
| `notify`                | `web/src/shared/notify.ts`: the only entry point                                   |
| Stack, countdowns, keys | `web/src/shared/ui/toast-store.ts`                                                 |
| Card, host              | `web/src/shared/ui/UiToast.vue`, `UiToastHost.vue` (mounted once in `app/App.vue`) |
| Failure of a command    | `web/src/shared/failure-toast.ts`, spread into `useMutation`                       |
| Bulk wording            | `web/src/shared/bulk-outcome.ts`, used by `useBulkAction` and Maintenance          |

## Decisions

- In-house, no dependency: the behaviour is small, and an error must be announced assertively.
- Errors persist. Trying the action again dismisses the old failure, so nothing stale stays up.
- Results are raised from `useMutation({ onSuccess, onError })`, so they arrive after the page is left.
- A bulk outcome is reported even when the user changed tab or page while it ran.

## Out of scope

`window.confirm`, a notification history, OS notifications, swipe to dismiss, backend changes.

## Verify

`just check`, and the audit harness (`web/audit.html`) at 1280, 900, 390, 375 and 320 px in both appearances.
