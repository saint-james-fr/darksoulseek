# Multi-select on every list with a per-row action

**Status:** implemented (2026-12-30)
**Issue:** [#168](https://github.com/saint-james-fr/darksoulseek/issues/168) (audit table lives there)
**Branch:** `feat/multi-select-lists` · **Base:** `develop`

## Rule

A list gets a selection when its rows have a verb that makes sense on many at once, with no per-row choice.

## Verbs

| Surface | Bulk verbs | Command (existing, one per release or file) |
|---|---|---|
| Needs you: No source | Hunt again, Stop, Skip | `searchTrackNow`, `stopHunt`, `skipRelease` |
| Needs you: Out of retries | Hunt again, Skip | `searchTrackNow`, `skipRelease` |
| Hunt: Sources found, All green | Download | `downloadBest` |
| Hunt: Hunting | Stop | `stopHunt` |
| Transfers | Cancel | `cancelTransfer` |
| Handling | Try now | `retryRelease` (once per release) |

## Decisions

- No new backend command. The client sends the existing command once per item, in order, so every write still goes
  through `release::handle` and each refusal is reported for the row it concerns.
- `useSelection` holds the picked keys, drops those that leave the list, and clears when the tab or lane changes.
  Collection, Wantlist and Other use it too.
- `useBulkAction` unticks what succeeded, keeps what failed, and says how many of each.
- Bulk Skip asks for confirmation (`window.confirm`), since it unticks every track of several releases.
- Maintenance keeps its own selection state: its keys and apply pipeline are already in place.

## Out of scope

Needs you lanes without a row action, Maintenance orphan/extra/duplicate lanes, the release tracklist, manual search,
Settings job groups, new verbs on Collection.

## Verify

`just check`, and the audit harness (`web/audit.html#/needs-you`, `#/hunts`, `#/transfers`, `#/handling`).
