# ADR 0036: In-app updates for the desktop app

Status: Accepted (2026-12-20). Part of the release gate for 29 December 2026; closes the
"update checks" item left open in ADR 0032.

## Context
Once FerroSchem is installed, users should hear of a new version and install it from inside the
app, on macOS, Windows and Linux, from each installer ADR 0032 ships. The installers are not
signed by the operating systems' code signing, so the update path has to carry its own proof that
a file comes from the project. The web app already updates itself through its service worker.

## Decision
1. **A signed list per release.** The release workflow writes `latest.json` (format 1: product,
   version, date, notes from `CHANGELOG.md`, release page, and every installer with platform,
   kind, address, size and SHA-256) and signs it with minisign (Ed25519) into
   `latest.json.minisig` (`cargo xtask update-manifest`). Both are release assets. The app reads
   `https://github.com/ferromicro/ferroschem/releases/latest/download/latest.json`, which GitHub
   serves only for a published, non-pre-release release: publishing the draft is what releases
   the update.
2. **Trust.** The app accepts a list only with a valid signature by a key in
   `crates/update/src/keys.rs`, and an installer only when its size and SHA-256 match the list.
   The list is still parsed as hostile input (size, count, name and address limits, `https` only,
   plain `http` only to this computer for tests). Only versions newer than the running one are
   offered, so an old signed list cannot downgrade anyone. `FERROSCHEM_UPDATE_URL` points the
   check at another list for testing; the keys stay the built-in ones.
   Since 2026-12-28 every request of the desktop app and the command line trusts the system's own
   certificates beside the public ones (`crates/https`), so that it works on a network that
   inspects traffic. The list's signature does not depend on that.
3. **Keys.** `cargo xtask update-keygen` makes the pair. The secret key is kept by the owner
   outside the repository (kept offline, never on a build machine) and in the
   `LUNARSCHEM_UPDATE_KEY` secret of the public repository; the release job stops without it.
   To change keys, one release trusts both keys before the old one is dropped. A lost key means
   users install the next version by hand once.
4. **Installed copies update the way they were installed** (`Installation`, detected from the
   program's own path):
   - macOS app bundle (`.dmg`): the image is attached read-only and hidden, the new `.app` is
     copied with `ditto` beside the installed one, and at Restart the two are renamed. Copies run
     from the disk image or from a translocated folder are told to move to Applications first.
     The new bundle is written by the app itself, so it carries no quarantine flag.
     It is opened with `open -n`, so that it also starts while a second window of the old version is open. That
     window is neither closed nor asked about: it may hold unsaved work, and it runs on until its user closes it.
   - Portable folders (`.tar.gz`, Windows `.zip`, found by `LICENSE` and `NOTICE` beside the
     program): unpacked with the system `tar` into `.update-staged`; at Restart each top-level
     entry is replaced and the old ones wait in `.update-old`; files the user added stay.
   - AppImage (`$APPIMAGE`): the new file is written beside it and renamed over it.
   - Windows installer (`.msi`, program under Program Files or beside the installer's
     `Uninstall LunarSchem.lnk`; checked before the portable case, as both have the licence files): after the app quits, a hidden
     helper runs `msiexec /i ... /passive` (Windows asks for permission) and starts the app again.
   - Debian package: the system's package manager owns it, so the app downloads and checks the
     package and opens it in the software installer (`xdg-open`), and shows the
     `sudo apt install` command as well (owner, 2026-12-20).
   - Other copies (development builds, unknown layouts) hear of the release and get its page.
   The slow part (download, check, unpack) happens while the user works; Restart only renames.
   A small helper waits for the app to end, removes the old files and starts the new version.
   Leftovers and old downloads are cleared at the next start.
5. **Commands and hosts.** `app.update.check`, `.status`, `.download`, `.cancel`, `.install`,
   `.skip` and `.auto_check` (engine `app_update.rs`) keep the state in one `AppUpdates` handle
   shared by every tab's session and leave requests for the host; the engine has no network. The
   desktop host (`hosts/update_host.rs`) answers with `ferroschem-update` (L1, `crates/update`)
   on a worker thread. The web app and the CLI leave the handle unsupported with their reason.
   An AI assistant may check and read the status; download, cancel, install, skip and the
   automatic check are on the assistant block list.
6. **Automatic check on by default (owner, 2026-12-20).** Twenty seconds after start, then at
   most once a day, the desktop app reads the list. Nothing is downloaded or installed without a
   click; an automatic check that fails or finds a skipped version shows nothing. Preferences >
   Updates turns it off, shows the skipped version and has Check Now; File > Check for Updates
   (and the app menu on macOS, and the command palette) asks at any time. Settings live in the
   desktop preferences (`updates`).
7. **The notice.** A card in the bottom right corner (narrow screens: across the bottom, above
   the keyboard) offers the version with its notes (Update, Later, Skip This Version), shows the
   download with Cancel, and asks to restart; unsaved documents are asked about first, before
   anything is installed (ADR 0040).
8. **A public lab.** A throwaway public repository on the owner's account holds a stand-in app
   with a verbatim copy of `crates/update` and the same release workflow, with its own key. Its
   `e2e` workflow installs an older release with every installer kind on the platform runners and
   updates it to the newest with `update-lab --update-now`. It stays until the owner says
   otherwise, for hand tests on Windows ARM, Linux and the Raspberry Pi.

## Consequences
- Before the first public release: add `LUNARSCHEM_UPDATE_KEY` to the public repository's
  secrets, and keep an offline copy of the key.
- Every release must change the workspace version (the tag check already enforces it) and keep
  the `FerroSchem_<version>_<platform>.<kind>` file names, which the list and the app rely on.
- The Windows installer must keep its upgrade code across versions so that a new `.msi` replaces
  the old one; the lab checks this.
- Not done: delta updates, a beta channel, signing with the operating systems' code signing,
  and replacing an app the user may not write to (such as a bundle in an Applications folder of
  another account), which falls back to the release page.

## Found in the lab (2026-12-20)
- On Windows the program path may come back in the `\\?\C:\...` form and in any case; install
  detection compares Windows paths without prefix, slash style or case.
- An Intel build running under Rosetta reports `macos-arm64` as its platform, so its next update
  is the Apple silicon build (macOS warns that Rosetta apps stop opening in a later release).
- An unsigned or linker-only-signed bundle downloaded in a browser is refused as "damaged" on
  Apple silicon. The bundle is ad-hoc signed as a whole until Developer ID signing and
  notarization are set up; updates are unaffected (they are not quarantined).
