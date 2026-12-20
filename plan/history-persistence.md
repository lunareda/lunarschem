# Unsaved work recovery and saved undo history

Design: [ADR 0034](./adr/0034-unsaved-work-recovery-and-saved-history.md). Branch:
`feat/history-persistence`.

| Step | Work | Proof |
|---|---|---|
| 1 | Engine: `edit.history.export`, `edit.history.import`, `edit.history.clear`, `text_fingerprint` | round trip keeps documents, bookmarks and cursor; a changed file or a bad blob is refused without a crash; clear keeps the saved mark |
| 2 | UI: per-tab file fingerprint, history in `RestoredTabInput`, export helpers, "Keep undo history after closing" setting | restored tabs keep undo; the setting stops storing |
| 3 | Desktop recovery file with a lock per running app, kept on quit while tabs are unsaved, recovery prompt at start-up | a left-over file restores unsaved tabs; a file of a running app is not offered |
| 4 | Desktop history store: written on save, on closing a clean tab and on quit; read when a file opens | reopening a saved file keeps undo; an edited file does not |
| 5 | Web: history saved with each autosaved tab | reload keeps undo |

Status (2026-12-20): steps 1-5 done on the branch, tests listed in `plan/STATUS.md`.

Not in scope yet: histories spanning several sheet files, a quit prompt for unsaved tabs (the
recovery file covers quitting), keeping the overwritten branch.
