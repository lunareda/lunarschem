#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Lets Cargo fetch the LunarWave and LunarLayout git dependencies. Both are public, so no sign-in is
# needed. When TOKEN holds a read-only token (the LUNARWAVE_READ_TOKEN secret), it is used for
# them, which keeps the build working while either repository is still private.
set -euo pipefail
if [ -z "${TOKEN:-}" ]; then
  echo "No LUNARWAVE_READ_TOKEN: fetching LunarWave and LunarLayout as public repositories."
  exit 0
fi
# On somebody's computer the token would stay in their settings.
if [ "${RUNNER_ENVIRONMENT:-github-hosted}" != "github-hosted" ]; then
  echo "::error::This machine is not GitHub's, so its git settings stay as they are"
  exit 1
fi
for repo in lunarwave lunarlayout; do
  git config --global \
    url."https://x-access-token:${TOKEN}@github.com/lunareda/${repo}".insteadOf \
    "https://github.com/lunareda/${repo}"
done
echo "Using LUNARWAVE_READ_TOKEN for LunarWave and LunarLayout."
