# ADR 0035: Unsaved work recovery and undo history kept between sessions

Status: Accepted (2026-12-20). The app now asks before it quits, and what is given up there is not kept:
[ADR 0040](./0040-quitting-with-unsaved-work.md).

## Context
Undo history (ADR 0005) lives only in memory: one bounded stack of whole-document snapshots per
sheet, gone when a tab closes or the app quits. Two problems follow, and the first is worse:

1. **Desktop loses unsaved edits.** Quitting the app asks nothing and keeps only the list of open
   files, so unsaved edits are lost on quit, on a crash and when the system shuts down. The web
   build already autosaves each tab's text and its unsaved state to browser storage.
2. **Undo stops at the last start.** Reopening a file starts a new history, so bookmarks and the
   timeline are lost even when nothing else changed.

Keeping history on disk has risks of its own. A file changed outside FerroSchem (git, xschem,
another computer) no longer matches the saved history, and undoing would quietly replace its
content. History holds deleted content, so it must not land in a design folder that is committed.
Snapshots are large, and an old history must never stop a newer version from opening a file.

## Decision
1. **Recovery comes first.** The desktop app keeps a recovery file per running app in
   `<config dir>/ferroschem/recovery/`. A few seconds after a change it holds every tab with
   unsaved edits: its file path, its text in the file's format, its unsaved subcircuit sheets and
   its history (point 3). The file is removed when no tab has unsaved edits. On quit it stays when
   a tab still has unsaved edits, unless the user chose Quit Without Saving (ADR 0040). At start-up the app looks for files
   left by an app that is no longer running (each running app holds a lock on its own file) and
   asks whether to recover them. Recovered tabs open as unsaved and save to their own files.
2. **History is kept with the exact text it belongs to.** `edit.history.export` returns the root
   sheet's history as JSON: every snapshot as native-format text with its label, bookmark and
   selection, plus a fingerprint of the file text it was exported against.
   `edit.history.import` takes that JSON and the fingerprint of the text just loaded, and refuses
   it unless the two fingerprints match and the document was not edited since loading. This one
   rule makes it safe: a changed file only loses its history. The fingerprint
   (`text_fingerprint`, FNV-1a 64 and the length) is stable across builds and platforms.
3. **Native text, not serialized structs.** Snapshots are stored as native `.fsch`/`.fsym` text,
   which is versioned and round-trip tested, so a change to the in-memory types does not break
   an old history. A history that fails to read is dropped with a note; it never fails the open.
4. **Bounded and local.** Export keeps the newest 32 snapshots around the current one and at most
   8 MiB by default. Entries before the last change to a subcircuit sheet are cut, because
   undoing them would need the other sheets' files to change too; the overwritten branch is not
   kept. History is stored outside the design folder: `<config dir>/ferroschem/history/` on
   desktop (one file per design path, oldest removed past 256 files) and browser storage on web.
5. **When it is stored.** Desktop stores a tab's history when the file is saved and when a tab
   with no unsaved edits closes or the app quits; it loads it when a file is opened from disk.
   Recovery files carry the history of unsaved tabs. Web stores it with each tab it autosaves.
6. **The user can turn it off and clear it.** The setting "Keep undo history after closing" (on by
   default) stops all storing and loading of history; recovery of unsaved text stays.
   `edit.history.clear` drops every snapshot but the current one, for every sheet of the tab.

## Consequences
- Undo after a restart reaches the last change to a subcircuit sheet, not further. Saving
  histories that span several files is not supported yet.
- A file whose text the app rewrites the same way keeps its history; any byte change made
  outside FerroSchem drops it. Line-ending changes made by git count as changes.
- `EntryId`s are minted again on import, so nothing outside the session may keep them across
  restarts.
- The engine stays free of file access: the commands take and return JSON, and each app decides
  where the JSON lives, as for every other platform service (ADR 0006, ADR 0008).
