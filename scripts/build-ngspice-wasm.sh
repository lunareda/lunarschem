#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Reproducible Emscripten build of official BSD-3-Clause ngspice (batch + MEMFS), with
# XSPICE: the event-driven digital simulator and the code-model libraries (`*.cm`), built as
# WebAssembly side modules that the worker loads with `codemodel` (ADR 0024, plan M11B 1B).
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
if ! command -v node >/dev/null 2>&1; then
  echo "error: node not found on PATH (emsdk ships one; activate emsdk)" >&2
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


# Upstream ngspice-47 bug: a circuit parsed before a `codemodel` command keeps its per-device
# tables (model lists and statistics) sized for the old device count, and later loops over
# the new count read past them. `quit` then frees a garbage model pointer, which aborts the
# WebAssembly build ("memory access out of bounds" or an allocator abort). The fix grows
# every loaded circuit's tables whenever devices are added.
DEV_C="${SRC_DIR}/src/spicelib/devices/dev.c"
if ! grep -q 'FERROSCHEM-WASM' "${DEV_C}"; then
  echo "Applying the device-table growth fix to ${DEV_C} ..."
  python3 - "${DEV_C}" <<'PY'
import sys
path = sys.argv[1]
with open(path, "r", encoding="utf-8") as f:
    text = f.read()
old_head = """#if defined(XSPICE) || defined(OSDI)
#include "ngspice/fteext.h"  /* for ft_sim */
#include "ngspice/cktdefs.h" /* for DEVmaxnum */
"""
new_head = old_head + """#include "ngspice/ftedefs.h" /* for struct circ */
#include <string.h>

/* FERROSCHEM-WASM: circuits parsed before devices were added keep tables sized for the
 * old device count; grow them so loops over DEVmaxnum stay inside them. */
static void grow_circuit_tables(int old_num, int new_num)
{
  struct circ *c;
  int i;
  for (c = ft_circuits; c; c = c->ci_next) {
    CKTcircuit *ckt = c->ci_ckt;
    if (!ckt)
      continue;
    if (ckt->CKThead) {
      ckt->CKThead = TREALLOC(GENmodel *, ckt->CKThead, new_num);
      for (i = old_num; i < new_num; i++)
        ckt->CKThead[i] = NULL;
    }
    if (ckt->CKTstat) {
      STATistics *st = ckt->CKTstat;
      if (st->STATdevNum) {
        st->STATdevNum = TREALLOC(STATdevList, st->STATdevNum, new_num);
        memset(st->STATdevNum + old_num, 0, (size_t) (new_num - old_num) * sizeof(STATdevList));
      }
      if (st->devTimes) {
        st->devTimes = TREALLOC(double, st->devTimes, new_num + 1);
        st->devTimes[new_num] = st->devTimes[old_num];
        for (i = old_num; i < new_num; i++)
          st->devTimes[i] = 0.0;
      }
      if (st->devCounts) {
        st->devCounts = TREALLOC(size_t, st->devCounts, new_num + 1);
        st->devCounts[new_num] = st->devCounts[old_num];
        for (i = old_num; i < new_num; i++)
          st->devCounts[i] = 0;
      }
    }
  }
}
"""
old_relink = """  ft_sim->numDevices = DEVNUM;
  DEVmaxnum = DEVNUM;
"""
new_relink = """  if (DEVmaxnum > 0 && DEVNUM > DEVmaxnum)
    grow_circuit_tables(DEVmaxnum, DEVNUM);
  ft_sim->numDevices = DEVNUM;
  DEVmaxnum = DEVNUM;
"""
for old, new in ((old_head, new_head), (old_relink, new_relink)):
    if text.count(old) != 1:
        raise SystemExit(f"expected hunk not found once in {path}")
    text = text.replace(old, new, 1)
with open(path, "w", encoding="utf-8") as f:
    f.write(text)
PY
fi

# XSPICE builds a code-model preprocessor (cmpp) that runs during the build, so configure
# must know it is cross-compiling: cmpp is then built with the host compiler.
BUILD_TRIPLET="$("${SRC_DIR}/config.guess")"

CONFIGURE_FLAGS=(
  --build="${BUILD_TRIPLET}"
  --host=wasm32-unknown-emscripten
  --without-x
  --disable-debug
  --disable-openmp
  --with-readline=no
  --with-fftw3=no
  --disable-cider
  --disable-osdi
  --disable-shared
  --enable-static
)

if [[ ! -f "${OBJ_DIR}/Makefile" ]]; then
  echo "Configuring ngspice-${NGSPICE_VERSION} with emconfigure ..."
  # A main module that loads side modules is linked as position-independent code, so every
  # object in it needs -fPIC (CXXFLAGS covers the C++ device models).
  (
    cd "${OBJ_DIR}"
    emconfigure "${SRC_DIR}/configure" \
      "${CONFIGURE_FLAGS[@]}" \
      CFLAGS="-O2 -fPIC" \
      CXXFLAGS="-O2 -fPIC"
  )
fi

# Three changes to the generated makefiles, made again on every run so they hold after a
# reconfigure:
# 1. The code-model makefile runs `../cmpp/cmpp`, which is the WebAssembly build of cmpp when
#    cross-compiling; the host build is `../cmpp/build/cmpp`.
# 2. Code-model libraries are linked as Emscripten side modules (on every host, including
#    macOS, whose own linker flags in makedefs would otherwise apply).
# 3. The Icarus Verilog and GHDL co-simulation shims are native libraries for desktop
#    simulators; in the browser those runs go through the Local Bridge, so they are skipped.
ICM_MAKEFILE="${OBJ_DIR}/src/xspice/icm/GNUmakefile"
ICM_MAKEDEFS="${OBJ_DIR}/src/xspice/icm/makedefs"
XSPICE_MAKEFILE="${OBJ_DIR}/src/xspice/Makefile"
sed -i.orig -e 's|^\([[:space:]]*cmpp = \)\.\./cmpp/cmpp$|\1../cmpp/build/cmpp|' "${ICM_MAKEFILE}"
if ! grep -q 'FERROSCHEM-WASM' "${ICM_MAKEDEFS}"; then
  printf '\n# FERROSCHEM-WASM: code models as WebAssembly side modules\nLDFLAGS = -shared -sSIDE_MODULE=1\nEXTRA_CFLAGS = -fPIC -Wshadow\n' >> "${ICM_MAKEDEFS}"
fi
sed -i.orig -e 's|^SUBDIRS = mif cm enh evt idn cmpp icm verilog vhdl$|SUBDIRS = mif cm enh evt idn cmpp icm|' "${XSPICE_MAKEFILE}"
grep -q '^SUBDIRS = mif cm enh evt idn cmpp icm$' "${XSPICE_MAKEFILE}" || {
  echo "error: could not drop the co-simulation shims from ${XSPICE_MAKEFILE}" >&2
  exit 1
}

JOBS="$(detect_jobs)"
echo "Building ngspice-${NGSPICE_VERSION} (${JOBS} jobs) ..."
# The HICUM device model is C++, so programs link through em++.
emmake make -j"${JOBS}" -C "${OBJ_DIR}" CCLD=em++

# Code models: one WebAssembly side module per library, plus an index of the models each
# library holds, so the worker loads only the libraries a deck uses.
CM_LIBS=(spice2poly digital analog xtradev xtraevt table tlines)
CM_OUT="${OUT_DIR_ABS}/codemodels"
rm -rf "${CM_OUT}"
mkdir -p "${CM_OUT}"
CM_FILES=()
{
  printf '{\n  "version": 1,\n  "libraries": {\n'
  sep=""
  for lib in "${CM_LIBS[@]}"; do
    cm="${OBJ_DIR}/src/xspice/icm/${lib}/${lib}.cm"
    if [[ ! -s "${cm}" ]]; then
      echo "error: expected code-model library ${cm}" >&2
      exit 1
    fi
    cp "${cm}" "${CM_OUT}/${lib}.cm"
    CM_FILES+=("${CM_OUT}/${lib}.cm")
    models="$(grep -h '^[[:space:]]*Spice_Model_Name:' "${SRC_DIR}/src/xspice/icm/${lib}"/*/ifspec.ifs \
      | awk '{print $2}' | sort -u | awk '{printf "%s\"%s\"", (NR > 1 ? ", " : ""), $1}')"
    printf '%s    "%s": [%s]' "${sep}" "${lib}" "${models}"
    sep=$',\n'
  done
  printf '\n  }\n}\n'
} > "${CM_OUT}/codemodels.json"

# The main module exports only what the code models import (`-sMAIN_MODULE=2`), which keeps
# it far smaller than exporting every symbol.
EXPORTS_JSON="${WORK_DIR_ABS}/main-exports.json"
node "${SCRIPT_DIR}/ngspice-wasm-exports.cjs" "${CM_FILES[@]}" > "${EXPORTS_JSON}"

# Link the final ngspice binary through a small wrapper so libtool cannot strip
# Emscripten `-s...` options.
LINK_FLAGS=(
  -O2
  -sMAIN_MODULE=2
  "-sEXPORTED_FUNCTIONS=@${EXPORTS_JSON}"
  -sMODULARIZE=1
  -sEXPORT_NAME=createNgspice
  -sEXPORTED_RUNTIME_METHODS=FS,callMain
  -sALLOW_MEMORY_GROWTH=1
  -sMAXIMUM_MEMORY=536870912
  -sINVOKE_RUN=0
  -sEXIT_RUNTIME=0
  -sFORCE_FILESYSTEM=1
  -sENVIRONMENT=worker,node
  -sNO_DYNAMIC_EXECUTION=1
)
LINK_WRAPPER="${WORK_DIR_ABS}/emcc-link.sh"
{
  printf '#!/usr/bin/env bash\nset -euo pipefail\nexec em++ "$@"'
  printf ' %q' "${LINK_FLAGS[@]}"
  printf '\n'
} > "${LINK_WRAPPER}"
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
  "configure_flags": "${CONFIGURE_FLAGS[*]}",
  "emcc_link_flags": "${LINK_FLAGS[*]//${EXPORTS_JSON}/main-exports.json}",
  "codemodels": "codemodels/codemodels.json"
}
EOF

echo "Built ngspice-wasm artifacts:"
ls -lh "${OUT_DIR_ABS}/ngspice.js" "${OUT_DIR_ABS}/ngspice.wasm" "${OUT_DIR_ABS}/build-manifest.json" "${CM_OUT}"
