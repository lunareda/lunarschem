#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Readies a Mac of ours to build a release (ADR 0032). GitHub's machines are thrown away after the job; this
# one is somebody's computer. So everything the job downloads or installs goes into the runner's own folder, and
# what GitHub's machines bring along is looked for first.
set -euo pipefail

fail() {
  echo "::error::$1"
  exit 1
}

[ "$(uname -s)" = "Darwin" ] || fail "The machine that MACOS_RUNNER names is not a Mac"
[ "$(uname -m)" = "arm64" ] || fail "The machine that MACOS_RUNNER names is a Mac without Apple silicon"
xcrun --find clang > /dev/null 2>&1 || fail "Apple's build tools are missing. Run: xcode-select --install"

missing=()
for tool in rustup cargo git curl tar make bison flex perl shasum file otool hdiutil; do
  command -v "$tool" > /dev/null 2>&1 || missing+=("$tool")
done
if [ "${#missing[@]}" -gt 0 ]; then
  fail "Missing on this Mac: ${missing[*]}. The runner knows only the PATH it was set up with, in the file .path of its folder"
fi
# ngspice's release brings what these make, so they are needed only when make finds that out of date.
for tool in autoconf automake; do
  command -v "$tool" > /dev/null 2>&1 || echo "::warning::$tool is missing. Building ngspice may ask for it"
done
free=$(df -g "$GITHUB_WORKSPACE" | awk 'NR == 2 { print $4 }')
[ "${free:-0}" -ge 15 ] || fail "Only ${free:-0} GB are free on this Mac, and the build needs 15"

# Not the user's Rust and Cargo, with their settings and caches. They stay from one build to the next.
own="$RUNNER_TOOL_CACHE/lunarschem"
mkdir -p "$own/rustup" "$own/cargo/bin" "$RUNNER_TEMP/home"
{
  echo "RUSTUP_HOME=$own/rustup"
  echo "CARGO_HOME=$own/cargo"
} >> "$GITHUB_ENV"
echo "$own/cargo/bin" >> "$GITHUB_PATH"
sw_vers
xcrun --sdk macosx --show-sdk-version
