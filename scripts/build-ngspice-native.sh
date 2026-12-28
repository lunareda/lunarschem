#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Reproducible native build of official BSD-3-Clause ngspice-47 for desktop bundling
# (CLI batch + XSPICE + CIDER, relocatable under <bundle>/ngspice/).
set -euo pipefail

NGSPICE_VERSION="${NGSPICE_VERSION:-47}"
NGSPICE_URL="${NGSPICE_URL:-https://downloads.sourceforge.net/project/ngspice/ng-spice-rework/47/ngspice-47.tar.gz}"
NGSPICE_SHA256="${NGSPICE_SHA256:-894e649651f1838a14095e5a5439e7d3aa63e87ede14d283173fda4fcdef675f}"
OUT_DIR="${OUT_DIR:-target/ngspice-native}"
WORK_DIR="${WORK_DIR:-${OUT_DIR}/build}"
JOBS="${JOBS:-$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4)}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

to_abs_path() {
  local p="$1"
  if [[ "$p" == /* ]]; then
    printf '%s\n' "$p"
  else
    printf '%s/%s\n' "${REPO_ROOT}" "$p"
  fi
}

OUT_DIR_ABS="$(to_abs_path "${OUT_DIR}")"
WORK_DIR_ABS="$(to_abs_path "${WORK_DIR}")"
CACHE_DIR="${WORK_DIR_ABS}/cache"
SRC_PARENT="${WORK_DIR_ABS}/src"
SRC_DIR="${SRC_PARENT}/ngspice-${NGSPICE_VERSION}"
OBJ_DIR="${WORK_DIR_ABS}/obj"
STAGE_DIR="${OUT_DIR_ABS}/stage"
TARBALL="${CACHE_DIR}/ngspice-${NGSPICE_VERSION}.tar.gz"

verify_sha256() {
  local file="$1"
  local expected="$2"
  local actual=""
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "${file}" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "${file}" | awk '{print $1}')"
  else
    echo "error: neither sha256sum nor shasum found" >&2
    exit 1
  fi
  if [[ "${actual}" != "${expected}" ]]; then
    echo "error: sha256 mismatch for ${file}: got ${actual}, expected ${expected}" >&2
    exit 1
  fi
}

mkdir -p "${CACHE_DIR}" "${SRC_PARENT}" "${OBJ_DIR}" "${STAGE_DIR}"
if [[ ! -f "${TARBALL}" ]]; then
  echo "Downloading ngspice-${NGSPICE_VERSION} from ${NGSPICE_URL}..."
  curl -fsSL --retry 3 -o "${TARBALL}" "${NGSPICE_URL}"
fi
verify_sha256 "${TARBALL}" "${NGSPICE_SHA256}"

if [[ ! -d "${SRC_DIR}" ]]; then
  tar -C "${SRC_PARENT}" -xzf "${TARBALL}"
fi

# Without it, everything built here asks for the macOS of the build machine. The code models and the
# Verilog bridge come from the same make, so they follow it too.
if [[ "$(uname -s)" == "Darwin" ]]; then
  if [[ -z "${MACOSX_DEPLOYMENT_TARGET:-}" ]]; then
    MACOSX_DEPLOYMENT_TARGET="$(sed -n 's/^minimum-system-version = "\(.*\)"/\1/p' \
      "${REPO_ROOT}/apps/lunarschem-desktop/Cargo.toml")"
  fi
  if [[ -z "${MACOSX_DEPLOYMENT_TARGET}" ]]; then
    echo "error: no minimum-system-version in apps/lunarschem-desktop/Cargo.toml" >&2
    exit 1
  fi
  export MACOSX_DEPLOYMENT_TARGET
  echo "Building for macOS ${MACOSX_DEPLOYMENT_TARGET} and newer"
fi

cd "${OBJ_DIR}"
"${SRC_DIR}/configure" \
  --prefix="${STAGE_DIR}" \
  --disable-debug \
  --enable-xspice \
  --enable-cider \
  --without-x \
  --with-readline=no \
  --with-fftw3=no \
  --disable-openmp

make -j"${JOBS}"
make install

# The bundle is moved after the build, so spinit may not name the build folder: it loads the
# code models from $LUNARSCHEM_NGSPICE_LIB, which LunarSchem sets when it runs this ngspice
# (ngspice reads an unknown $variable from the environment). fftw3 and OpenMP stay off so the
# binary needs only the system C library on the user's machine.
SPINIT="${STAGE_DIR}/share/ngspice/scripts/spinit"
STAGE_LIB="${STAGE_DIR}/lib/ngspice" perl -pi -e 's/\Q$ENV{STAGE_LIB}\E/\$LUNARSCHEM_NGSPICE_LIB/g' "${SPINIT}"
if grep -q "${STAGE_DIR}" "${SPINIT}"; then
  echo "error: ${SPINIT} still names the build folder" >&2
  exit 1
fi

echo "Staged native ngspice-${NGSPICE_VERSION} at ${STAGE_DIR}"
