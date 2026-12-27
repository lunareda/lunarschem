# ADR 0048: A few MCP tools, and skill files for agents

Status: Accepted (the tools); proposed (how the skill files reach agents)
Date: 2026-12-27

Replaces "Dynamic tool projection" in [ADR 0006](./0006-cli-mcp-control-channel-and-platform-io.md).

## Context

`tools/list` gave every command of the engine as a tool of its own: 245 of them, about 122 KB of text. An agent reads
all of it before it starts, and the more there are, the easier it is to pick the wrong one. The descriptions were the
catalog's labels, written for a menu.

The standalone server also had no way to open another file or to save one, so nothing an agent drew could be kept.

## Decision

1. **20 tools.** 16 are the commands that most work needs, with descriptions written for agents. `open_file` and `save_file`
   belong to a server with files of its own. `find_commands` and `run_command` reach every other command, so nothing is lost.
   With `--connect` the user opens and saves in the app: 18 tools. With `--assistant` it is those an assistant may run.
2. **Only the MCP layer changes.** The catalog, the commands and their schemas stay as they are for the app, the scripts and
   the command line. What a schema leaves open ("object"), `crates/mcp/src/rpc/tools.rs` fills in for agents. The name of any
   command still works as a tool name, for clients set up before.
3. **The same limits apply through `run_command`** and to each step of a batch: what an assistant may not run is refused there too.
4. **Mistakes that would pass in silence are told:** a symbol that was not found, a setting that does not exist, a new sheet or
   file in place of unsaved work.
5. **One skill, `skills/lunarschem/`,** in the open Agent Skills format: `SKILL.md` with the way of working, and one file each on
   simulation, layout and Verilog, which an agent reads when it needs them. A test keeps the names in it true to the catalog.
   One skill and not four, because every job needs the first part.

## Open

How agents get the skill. The format is the same for the agents we looked at, but the folders differ: most read
`.agents/skills` in a project, one reads its own. Proposed: a command that copies the folder into a workspace, and later the skills
extension of MCP itself, once more clients support it. Until then the user copies the folder.

## Consequences

- An agent finds a rare command in two calls instead of one.
- A new command is reachable at once, and becomes a tool only when most work needs it.
