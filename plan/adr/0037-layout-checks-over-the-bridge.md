# ADR 0037: Layout checks over the Local Bridge

Status: Accepted (owner, 2026-12-22).

## Context
Magic, KLayout and Netgen cannot run in a web page, so DRC, LVS and extraction worked only in the
desktop app and the CLI. People who keep FerroSchem and its tools on one computer and work from
another device, or from the web app on the same one, could simulate over `sim-bridge` but not check
a layout.

## Decision
1. **One more request.** `sim-bridge` answers `POST /v1/verify/run` with the token, origin check and
   size limits of the simulation request. `/health` lists the layout tools and PDKs it found, by
   name and without paths.
2. **The engine splits a check in two** (`verification/remote.rs`). The browser's session builds the
   request (layout bytes, the schematic's netlist, listed parameters) and turns the report into the
   same result as a check on this computer. The bridge runs the tools. Both use the code of the
   desktop app, so the reports are equal.
3. **What the browser may ask for is a list.** Paths, decks, the PDK folder and programs are the
   bridge's own; other parameters are dropped. `.include` and `.lib` lines are taken out of a netlist
   with a note. Compressed layouts are refused, and a layout may have 64 MB.
4. **Long checks keep the connection open.** The answer begins at once and carries a space every ten
   seconds until the report follows, so that a proxy or tunnel does not give up. When the browser
   goes away, the tool is stopped. One check runs at a time; simulations go on beside it.
5. **Remote use stays behind the user's own door.** The bridge listens on this computer only. To use
   it from elsewhere, the user puts an HTTPS proxy or a private network in front of it and allows the
   web address with `--allow-origin`. There is no option to listen on every address.
   (2026-12-26: `lunarschem-cli serve` can listen on other addresses, [ADR 0047](./0047-serving-the-web-app.md).)
6. **Library cells come the same way** (2026-12-23): `POST /v1/layout/cells` lists the cells of the PDK's
   GDSII libraries, or gives one cell with the cells it uses. The browser names a PDK, a library and a cell,
   never a path, and answers name no folders.

## Consequences
- A bridge of an older version answers 404; the web app then asks for an update of the CLI.
- `.mag` files are read in the browser only when the layout viewer can read them alone; cells in
  other files need the desktop app or a GDS file.
- Not done: a queue for several people on one bridge, and accounts. One token is one user.
