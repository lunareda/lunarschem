# ADR 0032: Release builds, installers and app icons

Status: Accepted (2026-12-15). Part of the release gate (M12) for the public release on
29 December 2026.

## Context
No release workflow existed: nothing built the desktop app and CLI for each operating system, put
them in installers, or deployed the web app. The apps also used an older icon (a wire and a node)
that is not the FerroSchem mark the FerroEDA site uses, and the desktop windows had no icon.

## Decision
1. **Version 0.1.0** for the first public release (owner, 2026-12-15). A release is a pushed tag
   `v<version>` that matches the workspace version; the workflow stops if they differ.
2. **One workflow, `.github/workflows/release.yml`.**
   - Desktop jobs: macOS on Apple silicon and on Intel (Apple silicon on a macOS 15 runner, since macOS 26 arm64 runners were too scarce to start the job; Intel on macOS 26),
     Windows x64 and Linux x64. Linux builds on the oldest supported runner, so the binaries
     run on older glibc.
   - Web job: ngspice for the browser in the Emscripten container, then `cargo xtask web
     --release`.
   - On a tag: a **draft** GitHub release with every file and `SHA256SUMS`, published by hand
     after a look, and the web app on GitHub Pages. A run by hand builds the chosen platforms
     (all, one desktop platform, or the web app) as run artifacts only; branch pushes do not
     start it, so fixing one platform does not rebuild the others. A newer run for the same
     branch and choice cancels the older one.
3. **Installers (owner, 2026-12-15)**:
   - macOS: `.dmg` for each architecture.
   - Windows: `.msi`, plus a portable `.zip`.
   - Linux: AppImage, `.deb` and a `.tar.gz`.

   The desktop app and the CLI ship together in each. They are built with `cargo-packager`
   (MIT OR Apache-2.0, pinned to 0.11.8 in the workflow, a build tool only), configured in
   `[package.metadata.packager]` of `apps/ferroschem-desktop/Cargo.toml`. It downloads its own
   WiX 3 and `create-dmg`. The release builds are not signed.
4. **Not signed for 29 December (owner, 2026-12-15).** The install notes tell users how to open
   an unsigned app: on macOS, right-click and choose Open; on Windows, More info and then Run
   anyway. macOS signing and notarization and Windows signing come later, with their secrets.
5. **Bundled `ngspice 47` fallback (updated for v0.1.0).** Desktop builds and portable archives
   can ship BSD-3-Clause `ngspice 47` side-by-side (`ngspice/bin/` or macOS
   `Contents/Resources/ngspice/bin/`), registered as `Source::Bundled` (lowest priority after
   command line, workspace, Preferences, env vars, and system `PATH`). Clean installs simulate
   immediately out of the box without overriding existing system toolchains. The web app continues
   to ship `ngspice 47` compiled to WebAssembly (`ngspice.js` + `ngspice.wasm` + XSPICE `*.cm`).
6. **Icons come from the brand marks.** The FerroSchem and FerroWave marks are the ones in the
   FerroEDA site's `public/brand/` folder (repository `ferro-eda/ferroeda.org`).
   - `apps/ferroschem-web/icons/icon.svg` is the FerroSchem mark, and every raster icon is drawn
     from it with `resvg` in `xtask/src/icons.rs` (MIT OR Apache-2.0, xtask only):
     - the web app's PNGs (`cargo xtask web`);
     - the desktop window icon `apps/ferroschem-desktop/assets/icon-256.png`, committed and
       embedded with `include_bytes!`;
     - the installers' PNGs, `icon.ico` and `icon.icns`, written by `cargo xtask icons` to
       `target/icons` (not committed).
   - The `.ico` and `.icns` files hold PNG images, written by the xtask itself.
   - FerroWave's window icon is drawn the same way from its mark, with
     `cargo xtask icons --svg <ferrowave.svg> --window <png> --out <dir>`, and kept in the
     FerroWave repository (`apps/ferrowave/assets/`).
   - The mark replaces the older hand-drawn icon, so there is one source to change.
7. **CI disk.** CI builds carry no debug info, which brought the test build from 34 GB to under
   4 GB; panics still name their file and line.

## Consequences
- Before the release: push the tag from the owner's machine once the hand checks pass, check
  the draft and publish it.
- GitHub Pages must be enabled for the repository (Settings > Pages > Source: GitHub Actions).
  FerroSchem goes public as a fresh repository, so the workflow moves with it, together with the
  `FERROWAVE_READ_TOKEN` secret until FerroWave is public too.
- A changed brand mark means copying the SVG into `apps/ferroschem-web/icons/icon.svg` and
  running `cargo xtask icons`.
- Still open: signing, a universal macOS build, ARM Linux and Windows builds, and update checks.
- **2026-12-25 (owner):** 0.1.0 is released for macOS on Apple silicon, Windows x64 and Linux x64 only. Intel Macs, Windows on ARM and
  arm64 Linux could not be tested in time. Their builds stay in the workflow, marked `opt_in`: a run by hand can still make one, a
  release does not. The updater keeps their names. Taking the mark away brings one back, with its files on the docs' install pages.
- **2026-12-28 (owner):** GitHub's Apple silicon machines were short, and the macOS job of 0.0.1 was cancelled without one. The repository
  variable `MACOS_RUNNER` can name a Mac of ours by the label of its self-hosted runner; the Apple silicon build of `release.yml` then
  runs there. Without the variable it runs on GitHub's `macos-15`, so connecting and disconnecting that Mac changes no code. The
  update key belongs to the environment of the release job and never reaches it. The job keeps what it downloads in the runner's folder
  (`.github/scripts/own-mac.sh`), and no other workflow reads the variable. The app still promises macOS 11: the job checks every
  program in it. Meant until 0.1.0.
