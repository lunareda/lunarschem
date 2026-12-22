# ADR 0021: Files a design names are found in xschem's order

Status: accepted (2026-12-13). Changes ADR 0015 (point 4).

## Context
The M11 stress test found that FerroSchem looked for a symbol or sheet in the sheet's own folder first and
then in the library folders, while xschem looks in the library folders first. When both places hold a file
of the same name the two tools picked different symbols, so the netlist differed (the IHP pad gallery is one
case). The command line and the desktop app each had their own copy of the search. The desktop also used
that search to decide where a child sheet is saved, so a different order could write a sheet over a library
file it was never loaded from.

## Decision
1. **One search, in `crates/files` (`AssetSearch`), used by the command line and the desktop.** A reference
   is tried as written, with `.sym` and `.fsym` swapped in, in each folder in turn; then by its last name
   only. A reference with `..` is refused.
2. **The order is xschem's:** the library folders in the order given, then the sheet's own folder. A
   reference that starts with `./` is looked up in the sheet's folder first. A `.` in the library path stands
   for the sheet's folder at that place in the list (in `resolve_project_lib_dirs` as well). A PDK's `sch/` folder
   beside a `sym/` folder in the list is searched after the library folders.
3. **A child sheet is saved to the file it was loaded from.** The desktop remembers that file for each sheet
   (`Session::sheet_sources`, kept by the host; no command reads or sets it). A sheet that was never loaded is
   written as a new file beside the design. The search is no longer used to choose where to save.
4. **A built-in part is matched by its path** (added 2026-12-22). When the built-in library has the reference,
   the search by last name only is skipped, so `devices/digital/not.sym` is not taken from some PDK's
   `tests/not.sym`. A library folder that is itself the reference's folder still holds it.

## Consequences
- Designs that relied on a same-named symbol beside the sheet now get the library one, as in xschem.
- Editing a sheet that came from a library folder still writes it back there, as xschem does.
- The browser has no folders and is unchanged.
- Files with the header `3.4.8RC file_version=1.2` keep their wire labels as written (decided at the same
  time, no code change; a test covers it).
