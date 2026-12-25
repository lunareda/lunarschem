#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Lets Cargo fetch the FerroSignal and FerroLayout git dependencies. Both are public, so no sign-in is
# needed. When TOKEN holds a read-only token (the FERROWAVE_READ_TOKEN secret), it is used for
# them, which keeps the build working while either repository is still private.
set -euo pipefail
if [ -z "${TOKEN:-}" ]; then
  echo "No FERROWAVE_READ_TOKEN: fetching FerroSignal and FerroLayout as public repositories."
  exit 0
fi
for repo in ferrosignal ferrolayout; do
  git config --global \
    url."https://x-access-token:${TOKEN}@github.com/ferromicro/${repo}".insteadOf \
    "https://github.com/ferromicro/${repo}"
done
echo "Using FERROWAVE_READ_TOKEN for FerroSignal and FerroLayout."
