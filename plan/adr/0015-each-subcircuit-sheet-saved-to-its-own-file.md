# ADR 0015: Each subcircuit sheet is saved to its own file

Status: accepted (2026-12-12). Extends ADR 0005 (section 4) and ADR 0006.

## Context
Saving inside a descended subcircuit wrote the child sheet over the parent's file, and edits to a child
were kept only in the session library after going up: Save wrote nothing for them, the tab closed without
asking, and web auto-save stored the child under the parent's path. Each sheet had its own history, and the
saved mark compared one entry with the history of whatever level was shown.

## Decision
1. **A tab's file holds the top sheet.** `doc.export { "sheet": "top" }` exports it whatever level is shown;
   the default stays the sheet shown. Hosts and web auto-save export the top sheet (`export_tab_text`).
2. **The saved mark is a root entry** (`Session::top_history_id`). Each child level carries its own mark, the
   entry at which it matched its file (`HierarchyEntry::sheet_saved`). A child left by ascending with edits is
   listed in `Session::unsaved_sheets` by its library key. The document reads as saved only when the root is
   on its mark and every child sheet matches its file (`matches_history_entry`).
3. **Every sheet goes to its own file, as in xschem.** `doc.sheets.unsaved` lists `{ name, format, text }`
   for each edited child sheet; a save request (`PlatformRequest::SaveFile` / `SaveFileAsDialog`) carries them
   in `sheets`, and once the host reports the save written, `doc.sheets.mark_saved` marks them saved. Save
   works at any level; Save As is refused below the top sheet, because it names the top sheet's file.
4. **Where a sheet goes:** desktop writes it to the file found for its name as when loading (the design's
   folder, the project's library folders, then the library folders), or else to a new file of that name next
   to the design. A name that would land on the design itself is refused. The browser has no folder, so each
   sheet is downloaded under its own name and kept as the sheet loaded with the design.
5. **Desktop loads child sheets next to the design.** `doc.subcircuit_refs` names the sheets and symbols the
   hierarchy refers to but the session lacks; the desktop host loads them from the same folders, repeating for
   sheets inside sheets.

## Consequences
- Unlike xschem, going up never asks to save the child: `hier.ascend` is a command and opens no dialog. The
  child's edits stay listed until a save, and the close question covers them.
- Editing a sheet that came from a library folder writes it back there, as xschem does.
- Web auto-save restores the top sheet only; child edits not yet saved are lost on a browser reload (the
  restored tab reads as changed). The CLI still writes the sheet shown with `--output`.
