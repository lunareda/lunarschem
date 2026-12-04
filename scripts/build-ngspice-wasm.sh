#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Reproducible Emscripten build of official BSD-3-Clause ngspice (batch + MEMFS).
set -euo pipefail

NGSPICE_VERSION="${NGSPICE_VERSION:-47}"
NGSPICE_URL="${NGSPICE_URL:-https://downloads.sourceforge.net/project/ngspice/ng-spice-rework/47/ngspice-47.tar.gz}"
NGSPICE_SHA256="${NGSPICE_SHA256:-894e649651f1838a14095e5a5439e7d3aa63e87ede14d283173fda4fcdef675f}"
OUT_DIR="${OUT_DIR:-target/ngspice-wasm}"
WORK_DIR="${WORK_DIR:-${OUT_DIR}/build}"
CLEAN_BUILD="${CLEAN_BUILD:-0}"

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
TARBALL="${CACHE_DIR}/ngspice-${NGSPICE_VERSION}.tar.gz"

if ! command -v emcc >/dev/null 2>&1; then
  echo "error: emcc not found on PATH (activate emsdk or use --docker)" >&2
  exit 1
fi
if ! command -v emconfigure >/dev/null 2>&1 || ! command -v emmake >/dev/null 2>&1; then
  echo "error: emconfigure/emmake not found on PATH" >&2
  exit 1
fi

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
    echo "error: SHA-256 mismatch for ${file}" >&2
    echo "  expected: ${expected}" >&2
    echo "  actual:   ${actual}" >&2
    exit 1
  fi
}

download_tarball() {
  mkdir -p "${CACHE_DIR}"
  if [[ -f "${TARBALL}" ]]; then
    echo "Using cached tarball: ${TARBALL}"
    verify_sha256 "${TARBALL}" "${NGSPICE_SHA256}"
    return 0
  fi
  echo "Downloading ngspice-${NGSPICE_VERSION} from ${NGSPICE_URL} ..."
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -o "${TARBALL}.part" "${NGSPICE_URL}"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "${TARBALL}.part" "${NGSPICE_URL}"
  else
    echo "error: neither curl nor wget found" >&2
    exit 1
  fi
  mv "${TARBALL}.part" "${TARBALL}"
  verify_sha256 "${TARBALL}" "${NGSPICE_SHA256}"
}

detect_jobs() {
  if command -v nproc >/dev/null 2>&1; then
    nproc
  elif command -v sysctl >/dev/null 2>&1; then
    sysctl -n hw.ncpu
  else
    printf '4\n'
  fi
}

if [[ "${CLEAN_BUILD}" == "1" ]]; then
  echo "Cleaning build directories in ${WORK_DIR_ABS} ..."
  rm -rf "${SRC_DIR}" "${OBJ_DIR}"
fi

mkdir -p "${OUT_DIR_ABS}" "${SRC_PARENT}" "${OBJ_DIR}"
download_tarball

if [[ ! -f "${SRC_DIR}/configure" ]]; then
  echo "Extracting ${TARBALL} -> ${SRC_PARENT} ..."
  rm -rf "${SRC_DIR}"
  tar -xzf "${TARBALL}" -C "${SRC_PARENT}"
fi

# Upstream ngspice-47 bug with --disable-xspice: cktsopt.c references OPT_ENH_RSHUNT
# in an #else branch even though optdefs.h only defines OPT_ENH_RSHUNT under #ifdef XSPICE.
CKTSOPT_C="${SRC_DIR}/src/spicelib/analysis/cktsopt.c"
if grep -q '^#else$' "${CKTSOPT_C}" && grep -q 'Option Rshunt available only with XSPICE enabled' "${CKTSOPT_C}"; then
  echo "Applying deterministic --disable-xspice fix to ${CKTSOPT_C} ..."
  python3 - "${CKTSOPT_C}" <<'PY'
import sys
path = sys.argv[1]
with open(path, "r", encoding="utf-8") as f:
    text = f.read()
old = """#else
    case OPT_ENH_RSHUNT:
        fprintf(stderr, "WARNING - Option Rshunt available only with XSPICE enabled.\\n");
        break;
#endif"""
new = "#endif"
if old not in text:
    raise SystemExit(f"expected --disable-xspice hunk not found in {path}")
with open(path, "w", encoding="utf-8") as f:
    f.write(text.replace(old, new, 1))
PY
fi

CONFIGURE_FLAGS=(
  --without-x
  --disable-debug
  --disable-openmp
  --with-readline=no
  --with-fftw3=no
  --disable-xspice
  --disable-cider
  --disable-osdi
  --disable-shared
  --enable-static
)

if [[ ! -f "${OBJ_DIR}/Makefile" ]]; then
  echo "Configuring ngspice-${NGSPICE_VERSION} with emconfigure ..."
  (
    cd "${OBJ_DIR}"
    emconfigure "${SRC_DIR}/configure" \
      "${CONFIGURE_FLAGS[@]}" \
      CFLAGS="-O2"
  )
fi

JOBS="$(detect_jobs)"
echo "Building ngspice-${NGSPICE_VERSION} (${JOBS} jobs) ..."
emmake make -j"${JOBS}" -C "${OBJ_DIR}"

# Link the final ngspice binary through a small wrapper so libtool cannot strip
# Emscripten `-s...` options.
LINK_WRAPPER="${WORK_DIR_ABS}/emcc-link.sh"
cat > "${LINK_WRAPPER}" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exec emcc "$@" \
  -O2 \
  -sMODULARIZE=1 \
  -sEXPORT_NAME=createNgspice \
  -sEXPORTED_RUNTIME_METHODS=FS,callMain \
  -sALLOW_MEMORY_GROWTH=1 \
  -sMAXIMUM_MEMORY=536870912 \
  -sINVOKE_RUN=0 \
  -sEXIT_RUNTIME=0 \
  -sFORCE_FILESYSTEM=1 \
  -sENVIRONMENT=worker,node \
  -sNO_DYNAMIC_EXECUTION=1
EOF
chmod +x "${LINK_WRAPPER}"

echo "Linking ngspice.js + ngspice.wasm ..."
rm -f "${OBJ_DIR}/src/ngspice" "${OBJ_DIR}/src/ngspice.js" "${OBJ_DIR}/src/ngspice.wasm"
emmake make -C "${OBJ_DIR}/src" EXEEXT=".js" CCLD="${LINK_WRAPPER}" ngspice.js

if [[ ! -s "${OBJ_DIR}/src/ngspice.js" ]] || [[ ! -s "${OBJ_DIR}/src/ngspice.wasm" ]]; then
  echo "error: expected ngspice.js and ngspice.wasm in ${OBJ_DIR}/src" >&2
  exit 1
fi

cp "${OBJ_DIR}/src/ngspice.js" "${OUT_DIR_ABS}/ngspice.js"
cp "${OBJ_DIR}/src/ngspice.wasm" "${OUT_DIR_ABS}/ngspice.wasm"

EMCC_VER="$(emcc --version | head -n 1 | tr -d '\r' | sed 's/"/\\"/g')"
cat > "${OUT_DIR_ABS}/build-manifest.json" <<EOF
{
  "ngspice_version": "${NGSPICE_VERSION}",
  "ngspice_url": "${NGSPICE_URL}",
  "ngspice_sha256": "${NGSPICE_SHA256}",
  "emcc_version": "${EMCC_VER}",
  "configure_flags": "--without-x --disable-debug --disable-openmp --with-readline=no --with-fftw3=no --disable-xspice --disable-cider --disable-osdi --disable-shared --enable-static",
  "emcc_link_flags": "-O2 -sMODULARIZE=1 -sEXPORT_NAME=createNgspice -sEXPORTED_RUNTIME_METHODS=FS,callMain -sALLOW_MEMORY_GROWTH=1 -sMAXIMUM_MEMORY=536870912 -sINVOKE_RUN=0 -sEXIT_RUNTIME=0 -sFORCE_FILESYSTEM=1 -sENVIRONMENT=worker,node -sNO_DYNAMIC_EXECUTION=1"
}
EOF

echo "Built ngspice-wasm artifacts:"
ls -lh "${OUT_DIR_ABS}/ngspice.js" "${OUT_DIR_ABS}/ngspice.wasm" "${OUT_DIR_ABS}/build-manifest.json"
