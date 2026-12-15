# ADR 0031: AI model downloads with approval, a site list and a quarantine

Status: Accepted (2026-12-14). Part 1 of the AI model feature for the 29 December release.
Numbers 0026 to 0030 are left for work being built at the same time (workspaces and external
model libraries), so the two do not clash when they merge.

## Context
The user wants the AI assistant, and coding assistants over MCP, to find SPICE models for ordinary
parts, download them and bring them into the component library. A file from the internet is
hostile input, and the assistant reads text that other people wrote, so neither the assistant nor
the page it found may decide alone what is downloaded.

## Decision
1. **The AI finds links with its own web tools.** FerroSchem never searches the web. It only
   downloads an address that the assistant passed to `model.fetch.request`.
2. **Commands.** `model.fetch.request`, `.list`, `.status`, `.approve`, `.reject`,
   `model.sources.list` and `model.sources.set`, all in `crates/engine/src/library/fetch.rs`.
   The engine has no network: an allowed download leaves `HostRequest::ModelFetch` for the app.
3. **The user allows each download.** The chat shows a card with the address, the site and the
   assistant's reason, with Allow, Allow and add site, and Refuse. `model.fetch.approve`,
   `model.fetch.reject` and `model.sources.set` are on the assistant block list, so neither the
   chat assistant nor an MCP client can press them.
4. **The chat turn waits.** While a download it asked for waits on the user, the turn holds its
   tool results (`StepState::AwaitingDownloads`) and goes on once every card is answered. A new
   message from the user ends the wait.
5. **Only listed sites.** Downloads come from an editable list of sites (Preferences > AI > Model
   downloads). The built-in list, `crates/engine/assets/model-sources.txt`, holds open-source
   projects and a few component makers' sites. By the project owner's decision (2026-12-15) that
   file is the one the brand check leaves alone (`ALLOWED_FILES` in `xtask/src/brand.rs`); the
   makers are named nowhere else. An address on another site is still checked
   and shown, and needs Allow and add site. Rules: `https` only, port 443, no user name in the
   address, no IP addresses or local names, no `..`, at most 5 redirects, each one checked again.
6. **Strict content checks.** The file is sorted by its content, not its name: text model files
   up to 5 MB and zip archives up to 20 MB are kept; web pages and programs are refused. A kept
   file goes into a quarantine folder by its SHA-256, outside every project. Unpacking a zip and
   importing belong to the external library work.
7. **The AI sees summaries only.** When a download finishes, the engine keeps its bytes (64 MB
   at most, oldest dropped first) and checks it once with `model.inspect`; `model.fetch.status`
   carries a short summary (models and pins, license, encrypted or not, what needs converting),
   never the file's text. Agents may not call `model.convert`, may not pass `path` or
   `archive_path` to the model commands (`assistant_param_refusal`), and a call by download
   leaves the text and the test circuit out of its answer.
9. **Wired into the external model commands (ADR 0026).** `model.inspect`, `model.validate`,
   `model.convert` and `model.import` take `"download": <id>` in place of the file, on desktop and
   in the browser alike. Importing stays the user's: the finished download's card shows the
   license and models and an Import button that opens the Import Model File dialog on the file,
   recording where it came from. A file under the maker's own terms is used on this computer and
   kept out of git by default; an encrypted file is named as one that ngspice cannot read; a site
   that answers with a sign-in page is refused with a note to download the file in a browser.
8. **Desktop and web.** The desktop app downloads on a worker thread. A web page cannot fetch from
   other sites, so it asks the Local Bridge (`POST /v1/models/fetch` on `ferroschem-cli
   sim-bridge`, which applies the same rules) and checks the answer's hash and kind again. With
   no bridge the user downloads the file in the browser and drops it in.

## Consequences
Two small HTTP clients (desktop host and the CLI bridge) share one download routine in the engine,
behind the `Fetcher` trait, so the rules are written and tested once. A manufacturer's site has to
be added by the user before its files can be downloaded without a question.
