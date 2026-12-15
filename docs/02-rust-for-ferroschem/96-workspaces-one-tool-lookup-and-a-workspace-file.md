# Chapter 96: Workspaces, One Tool Lookup and a Workspace File

Before this chapter, FerroSchem found its programs in several places at once. The simulator
runner read `NGSPICE`, the HDL runner looked on `PATH`, the layout checks had their own
search, and the desktop app probed again for the Environment page. A path set in one place was
not seen by the others. Projects had `ferroschem.toml`, but it only held a few netlist and
library settings. This chapter covers the workspace: a folder with one settings file, read the
same way by the desktop app, the web app and the command line, and one tool lookup that every
runner uses.

## One tool lookup

`crates/toolpaths` is a layer 0 crate with no FerroSchem dependencies. It names every program or
folder FerroSchem runs (`Tool::ALL`: ngspice and its script and library folders, the Verilog-A
compiler, a C compiler, the Verilog and VHDL simulators, the layout tools, Python, Tcl and the
PDK root) and answers one question: which path, and where did it come from?

```rust
pub enum Source { Automatic, EnvVar(&'static str), Preferences, Workspace, Local, CommandLine }

pub fn resolve(tool: Tool) -> Option<ResolvedTool>; // path + source
pub fn program(tool: Tool) -> PathBuf;               // the path, or the bare name
```

The answer is the highest layer that sets the tool, lowest first: found automatically, an
environment variable, Preferences, the workspace file, the local file, a command line flag. The
layers sit in a process-wide `RwLock`, set with `set_layer(Layer::Workspace, map)` and cleared
with `clear_layer`. Every runner (simulation, HDL, layout checks, the Tcl host, the Python host)
asks it instead of reading its own variable, so a path set anywhere is seen everywhere.

`status(tool, true)` adds whether the path exists and the program's version, for the Tools page
and `doctor`. Versions run the program with a short time limit, so the app asks only from its
probe thread.

### The PATH an app starts with

An app started from the desktop does not get the PATH of the user's shell, so programs installed
under the home folder or a package manager's folder were "not found" in the app and found in a
terminal. `init_search_dirs()` asks the login shell for its PATH once, on the probe thread, with a
time limit, and adds the usual install folders. It is never called on wasm.

## The workspace file

`ferroschem.toml` grows into the workspace file; `ferroschem.yaml` is an equal choice, read into
the same `ProjectConfig`. Both in one folder is an error, since the app could not tell which one
the user edits. Next to it, `ferroschem.local.toml` (or `.yaml`) holds what is true only on this
computer and is git-ignored.

```toml
[workspace]
schema = 1
members = ["cells/amp", "cells/bias"]

[pdk]
name = "sky130A"
root = "$PDK_ROOT"
corner = "tt"

[tools]            # usually in the local file
ngspice = "~/tools/ngspice/bin/ngspice"

[corners.ss]
temperature = "125"

[testbenches.amp_ac]
file = "tb/amp_ac.sch"
corners = ["tt", "ss"]
limits.gain_db = { min = "40" }

[ai]
provider = "local"
```

Paths are relative to the file; `$VAR`, `${VAR}` and `~` expand. API keys are never read from it:
`validate` reports a key-like setting as a problem. `schema` lets a later FerroSchem migrate an
old file and refuse a newer one with a clear message.

`load_workspace(dir, &vfs)` (in `crates/script`) finds the files, parses and checks them, merges
the shared and local file and returns `LoadedWorkspace`. The VFS is the same trait the script
host uses, so the web app loads from a `MemoryVfs` filled from a picked folder.
`settings()` lists every value with the layer it came from, which the settings view and
`ferroschem-cli config list` show. `edit::set_in_text` changes one key in the file's own text,
keeping the comments and order of a TOML file; a YAML file is rewritten, since YAML has no editor that keeps comments.

## The engine and trust

`Session::install_workspace` keeps the loaded workspace; `workspace.info` and `workspace.check`
are engine commands with schemas like every other. A workspace can set programs that FerroSchem
will run, so the tool layer is applied only once the workspace is trusted:
`tools_fingerprint()` hashes the tools table, the PDK root and startup scripts of both files.
The desktop app keeps the trusted fingerprint per folder and asks again when it changes. A
workspace with none of these is trusted without a question. The web app starts no programs and
never asks.

## In the app

The UI crate holds the window's workspace in `WorkspaceUi`: its root, its design files, recent
workspaces, trusted fingerprints and the Preferences tool paths. Each tab has its own session,
so `sync_workspace_tab` gives a new empty tab the window's workspace when it becomes active and
re-applies the tool layer for the active tab.

- **File > Open Workspace** and the Start page open a folder; opening one file still finds the
  nearest workspace. The title bar and Start page show its name.
- **The Workspace page** lists its files, its problems and every setting with its layer, and saves
  one setting into the shared or the local file.
- **Preferences > Tools** shows each tool's status, version, path and where the path came from,
  with Browse, Detect again and Reset to automatic. The Environment page links to it.

- **The file tree and search.** Files are grouped by folder. The filter narrows the tree, and
  Search Inside Files looks for the same text in every design and settings file; a hit opens
  its file. `search_texts` is a pure function in the UI crate, so the desktop app (reading the
  disk) and the web app (reading the picked folder) give the same results.
- **Live reload.** The desktop app looks at the settings files every two seconds while a
  workspace is open (`platform_io/workspace_watch.rs`). When one changed and reads differently
  from what is loaded, the workspace is read again, the trust question is asked if its tool
  paths changed, and a note says so. Saving a setting from the app changes nothing twice,
  because the file then reads the same as what is loaded. Other tabs take the new settings
  when they are shown, since `sync_workspace_tab` replaces an older copy of the same workspace.
- **Open files.** When the workspace is closed or the app quits, the workspace's open files go
  into the local file's `[session]` table; opening the workspace opens them again, the one
  shown last in front. Only the local file holds them, since they are one person's.
- **AI provider.** `[ai] provider` names a provider by its id or name, and `model` a model.
  When the user has that provider in Preferences > AI, opening the workspace picks it; when not,
  a note says so. A coding assistant is a program, so it is started only once the workspace's
  tools are trusted.

The UI crate never touches the disk: it pushes `PlatformRequest::OpenWorkspace`,
`BrowseToolPath` and `SaveWorkspaceSetting`, and the desktop app does the work in
`platform_io/workspace_files.rs`. The web app reads the picked folder once
(`files/workspace_web.rs`); its copy is read-only, so saving a setting tells the user to use the
desktop app or the command line.

## The command line

`ferroschem-cli` gains `new`, `init`, `check`, `doctor`, `tools`, `config get/set/unset/list`,
`pdk use`, `list`, `test`, `clean`, `lock`, `watch` and `completions`, and a global
`--workspace <dir>`. `check` reads the files and reports problems; `doctor` also checks the
programs and the ngspice bridge and prints how to fix what is missing. `test` runs the named
testbenches over their corners and checks the limits, for CI. `init` writes relative paths and
leaves out what is already the default.
