# ADR 0026: Workspaces and one tool lookup

Status: Accepted (2026-12-14). Plan agreed with the user on 2026-12-14 and locked the same day.

## Context
Each runner found its programs on its own (environment variables, `PATH`, its own search), so a
path set in one place did not reach the others, and an app started from the desktop often did
not see programs that a terminal found. `ferroschem.toml` held only a few project settings.
Users want a folder that carries its own settings, like a project in a code editor, that the
desktop app, the web app and the command line all read the same way.

## Decision
1. **One tool lookup.** A new layer 0 crate, `crates/toolpaths`, names every program and folder
   FerroSchem runs and resolves each through layers, lowest first: found automatically,
   environment variable, Preferences, workspace file, local file, command line. It records where
   each path came from. Every runner asks it.
2. **PATH.** The desktop app reads the login shell's PATH once at start, off the UI thread and
   with a time limit, and adds the usual install folders.
3. **Workspace file.** `ferroschem.toml` grows into the workspace file; `ferroschem.yaml` is an
   equal choice; both at once is an error. A git-ignored `ferroschem.local.toml` or `.yaml`
   holds what is true on one computer. It adds `[workspace]` (schema version, members),
   `[tools]`, named `[corners]` and `[testbenches]`, `[ai]` and the PDK and library settings.
   Paths are relative to the file and expand `$VAR` and `~`. API keys are never read from it.
4. **Trust.** A workspace's tool paths, PDK root and startup scripts are used only after the user
   says yes once per folder, and again when they change. The browser starts no programs and
   never asks.
5. **App.** File > Open Workspace, recent workspaces with an option to reopen the last, the
   workspace name in the title bar and Start page, a Workspace page with files, problems and a
   settings view that saves into the shared or local file, and Preferences > Tools.
6. **Extras.** A file tree and search inside the workspace's files; the desktop app reads
   the settings files again when they change on disk; the workspace's open files are kept in
   the local file and reopened; `[ai]` picks a provider the user has set up, and a coding
   assistant only once the tools are trusted.
7. **Web.** Opening a folder reads its workspace file; PDK, libraries and simulation defaults
   apply; the tools table is skipped with a note. Its copy is read-only.
8. **CLI.** `new`, `init`, `check`, `doctor`, `tools`, `config`, `pdk use`, `list`, `test`,
   `clean`, `lock`, `watch`, `completions` and `--workspace`.

## Consequences
- A path set in Preferences or a workspace reaches every runner, and Preferences > Tools and
  `doctor` show where each path came from.
- Opening a folder from someone else no longer runs their programs without a question.
- The UI crate reaches the disk only through `PlatformRequest`, as before; the desktop app writes
  settings files and the web app cannot.
- YAML files are rewritten when a setting is saved, so their comments are lost; TOML keeps them.
