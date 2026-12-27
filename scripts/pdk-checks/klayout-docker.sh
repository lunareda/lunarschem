#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Stands in for `klayout` where the installed one cannot run a PDK's rules (GF180MCU needs Ruby 3):
# runs the KLayout of a container image on the same files. Use it with
#   KLAYOUT_BIN=$PWD/scripts/pdk-checks/klayout-docker.sh
# The PDKs are mounted read-only and the container has no network. The run's folder is the only one
# it can write to.
set -eu
image=${KLAYOUT_IMAGE:-hpretl/iic-osic-tools:latest}
pdks=${PDK_ROOT:-$HOME/pdks}
run=$(pwd -P)
# The layout may be a link in the run's folder to a file elsewhere: mount that file as well.
links=
for f in "$run"/*; do
    [ -L "$f" ] || continue
    target=$(realpath "$f")
    links="$links -v $target:$(readlink "$f"):ro"
done
# Paths with spaces are not supported by this list.
# shellcheck disable=SC2086
exec docker run --rm --network none $links \
    -v "$pdks:$pdks:ro" -v "$run:$run" -w "$run" \
    -e PDK_ROOT="$pdks" -e PDK="${PDK:-}" -e QT_QPA_PLATFORM=offscreen -e HOME=/tmp \
    --entrypoint /foss/tools/klayout/klayout "$image" "$@"
