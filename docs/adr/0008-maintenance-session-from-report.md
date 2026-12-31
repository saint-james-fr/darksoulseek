# ADR 0008: Maintenance session hydrates from saved report

## Status

Accepted (2026-12-02)

## Context

Maintenance scans can take minutes on a large library and write `maintenance-*.json` on disk. The UI kept results only in Vue Query memory, so leaving the page cleared findings even though reports existed. Users expect the hub to behave like a session tied to the latest report, not a one-shot command.

## Decision

- The Maintenance page **loads the newest full-library maintenance JSON** on mount (`load_library_maintenance` with no path). Release-scoped reports are ignored for hub hydrate.
- A new scan **replaces** the in-memory session when it completes; cancel leaves the previous session intact.
- A scan is one pass: the page's rows, the saved plan and the markdown report come from the same reads. It is refused, and
  saves nothing, while the library folder is away, because every file would look missing.
- A scan changes no song. It removes only the hidden scratch files (`.dss-<process>-<number>`) that a killed rewrite left beside
  the filed songs: inside the library, untouched for a day, and only when that process no longer runs.
- **Apply** always reads the report path shown in the session (same gate as today: paths listed in JSON only).

## Consequences

- Reports are the source of truth for viewing; scan is explicit refresh.
- Daemon and desktop share the same command surface.
- Older reports remain on disk; UI defaults to latest, not a picker (YAGNI).
- Dropping a duplicate copy unfiles its tracks through `release::handle`, then deletes the file itself rather than through
  a job: the user is waiting for the answer. A crash in between leaves an untracked file, which the next scan lists.
