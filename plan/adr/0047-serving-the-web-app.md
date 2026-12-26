# ADR 0047: `lunarschem-cli serve`, the web app with the files and tools of a computer

Status: Accepted (owner, 2026-12-26). Amends ADR 0037, item 5.

## Context
People want the LunarSchem of their own computer on a phone, a tablet or another computer, at home or away.
The web app on its own keeps files in the browser and reaches only the tools of a Local Bridge, which
listens on its own computer.

## Decision
1. **One command.** `lunarschem-cli serve [<folder>]` gives the web app, the folder, the libraries, the PDKs and the
   tools at one address. The installers and portable archives carry the web app in a `web` folder,
   without the PDK packs, the browser's simulator and the offline files, which it does not need.
2. **The user picks the address and port** (`--host`, `--port`). The default is this computer only. We do
   not pick or set up a VPN: any network that reaches the address works.
3. **A key on every request** except the app's own files. It is in the link after `#`, so it is not sent
   with the page request; the page takes it out of the address bar and keeps it in the browser. Requests from
   other pages are refused by their origin.
4. **Plain HTTP, with a warning.** Without HTTPS others on the network can read the traffic and the key, and
   browsers turn off some features. `serve` says so when it starts at another address than this computer's. It makes
   no certificate; an HTTPS proxy can stand in front.
5. **Only the served folder can be changed.** Paths that lead out of it, also through links, are refused.
   Libraries and PDKs are read only. Whoever has the key can change the folder and run its tools.
6. **Nobody's work is overwritten silently.** A save names the state of the file it started from. When the
   file has changed since, nothing is written and the app asks.
7. **The web app on its own is unchanged.** The page works this way only when `serve` puts its mark in it.

## Names and logos
The licence stays GPL-3.0-or-later. `TRADEMARK.md` now says that using the programs, also in a
company, and sharing unmodified copies for personal or teaching use are free, while offering them to
others as a service or product under our names or logos needs written permission.

## Consequences
- One key is one user: there are no accounts, and no live view of what another person changes.
- Not in the browser yet: Python scripts, making a layout from Verilog, assistants in the terminal, making or
  cleaning workspaces. The desktop app and the command line do these.
- The release builds the web app before the installers, also for a rehearsal of one platform.
