# Chapter 77: FerroWave as a Pinned Git Dependency

The waveform core, the SPICE `.raw` reader and the viewer widget now live in their own repository,
`ferro-eda/ferrowave`. FerroSchem no longer has `crates/waveform`, `crates/waveform-raw` or
`crates/waveform-egui`; it builds against FerroWave's tag `v0.1.0`. This chapter explains how Cargo
does that and what it means day to day.

## 1. Mental model

A workspace dependency can point at a git repository instead of a folder:

```toml
[workspace.dependencies]
ferrowave      = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
ferrowave-raw  = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
ferrowave-egui = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
```

Cargo clones the repository once into `~/.cargo/git`, checks out the tag, and finds each crate by its
package name anywhere in that checkout. Member crates then say `ferrowave.workspace = true`, exactly
as they do for any other shared dependency.

## 2. The tag, the lock file and repeatable builds

A tag is a name, and a name can be moved. `Cargo.lock` records the commit the tag pointed to when the
lock was written:

```text
source = "git+https://github.com/ferro-eda/ferrowave.git?tag=v0.1.0#f3fd8add..."
```

So two people building the same FerroSchem commit get the same FerroWave code, even if someone later
moves the tag. To take a newer FerroWave, tag it there, change the tag here, run `cargo update -p
ferrowave`, and commit `Cargo.toml` and `Cargo.lock` together.

## 3. A private repository

While FerroWave is private, fetching it needs a GitHub sign-in. Cargo's built-in git client does not
use your usual git credentials, so `.cargo/config.toml` asks it to run the `git` command instead:

```toml
[net]
git-fetch-with-cli = true
```

On your own computer that uses whatever `git clone` already uses. In CI the workflow adds a read-only
token, kept as the `FERROWAVE_READ_TOKEN` secret, with a `url.insteadOf` rule, so the clone signs in
without the token ever appearing in a file in the repository.

## 4. Working on both repositories at once

Pushing a tag for every small change would be slow. Keep both checkouts side by side and add a
`.cargo/config.toml` in the folder above them, outside both repositories:

```toml
[patch."https://github.com/ferro-eda/ferrowave.git"]
ferrowave      = { path = "ferrowave/crates/ferrowave" }
ferrowave-raw  = { path = "ferrowave/crates/ferrowave-raw" }
ferrowave-egui = { path = "ferrowave/crates/ferrowave-egui" }
```

Cargo reads config files in every folder above the project, so FerroSchem now builds against your
local FerroWave, and nothing about the patch is committed. Delete the file to go back to the tag.

## 5. Layers across a repository boundary

`cargo xtask layers` reads each crate's `Cargo.toml`. FerroWave's crates are no longer FerroSchem
crates, so the rule for them is simpler: `ferrowave` and `ferrowave-raw` are plain libraries any layer
may use, while `ferrowave-egui` draws with egui and is listed with the UI crates, so only L4
(`ui-egui`) may depend on it. FerroWave keeps its own layer, UI and brand checks in its own CI.

## 6. Two copies of egui

The widget's functions take `egui::Ui`. If FerroWave asked for a different egui version than
FerroSchem, Cargo would build both, and an `egui::Ui` from one would not be the type the other
expects. Both repositories therefore use the same egui version and bump it together.

## 7. Paths changed with the move

Before the tag, FerroWave grouped its files into folders (`model/`, `analysis/`, `layout/`, `render/`
in the core; `state/`, `paint/`, `interact/`, `menus/`, `analysis/`, `spec/` in the widget). The crate
roots re-export the same names, so `ferrowave::WaveformDataset` still works, but deeper paths moved:
FerroSchem's host now says `waveform::state::saved_view::WaveformView` where it used to say
`waveform::view::WaveformView`.
