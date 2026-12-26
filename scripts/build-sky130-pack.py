#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Package the opt-in SkyWater 130A (Apache-2.0) analog core subset into
`sky130-core-v1.zip` + `sky130-core-v1.json` for lazy Desktop and Web loading.

With `--download` nothing is needed but the network: the PDK files come from the public releases
of the open_pdks builds, pinned by checksum, and the pack must have the checksum that the apps
expect. The release workflow builds the pack this way."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile


# The open_pdks build the pack is made from. New files need a new pack name (`-v2`), see
# `crates/engine/src/library/pdk_pack.rs`.
DOWNLOAD_BASE = (
    "https://github.com/fossi-foundation/ciel-releases/releases/download/"
    "sky130-1689ac3f2dc763876eaf967227c7dfe831b031ae/"
)
DOWNLOADS = {
    "common.tar.zst": "92e3deed352b9a1aa53d47bc8f3de75e40dec013809c109d36ed4e8d13f74036",
    "sky130_fd_pr.tar.zst": "79ac105aa2710acf358572aa3762b065bcdd9ed408dc64f3c32d9fb71cdd287e",
}
PACK_SOURCE = Path(__file__).resolve().parent.parent / "crates/engine/src/library/pdk_pack.rs"

# The Apache-2.0 text, which must travel with every copy of these files.
LICENSE_REL = "libs.tech/xschem/LICENSE"
ALLOWED_REL_PREFIXES = (
    "libs.tech/xschem/sky130_fd_pr/",
    "libs.tech/ngspice/",
    # `SKYWATER_MODELS` in the PDK's xschemrc, read by every sheet drawn for this PDK.
    "libs.tech/combined/",
    "libs.ref/sky130_fd_pr/spice/",
)
ALLOWED_EXACT = {
    "libs.tech/xschem/xschemrc",
    LICENSE_REL,
    "LICENSE",
    "NOTICE",
}
EXCLUDED_REL_PREFIXES = ("libs.tech/combined/test/",)
ALLOWED_EXTS = {".sym", ".lsym", ".spice", ".lib", ".inc", ".mod", ".cir", ".txt", ".md"}


def collect_files(sky130_dir: Path) -> list[tuple[Path, str]]:
    files: list[tuple[Path, str]] = []
    for path in sorted(sky130_dir.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(sky130_dir).as_posix()
        if rel in ALLOWED_EXACT:
            files.append((path, f"sky130A/{rel}"))
            continue
        if rel.startswith(EXCLUDED_REL_PREFIXES):
            continue
        if any(rel.startswith(prefix) for prefix in ALLOWED_REL_PREFIXES):
            if path.suffix.lower() in ALLOWED_EXTS or path.name in {"xschemrc", "LICENSE"}:
                files.append((path, f"sky130A/{rel}"))
    return files


def download_pdk(into: Path) -> Path:
    """Fetch and unpack the pinned PDK files (needs `zstd` and `tar`)."""
    for name, sha256 in DOWNLOADS.items():
        archive = into / name
        print(f"Downloading {name}...")
        with urllib.request.urlopen(DOWNLOAD_BASE + name, timeout=120) as src, archive.open("wb") as out:
            shutil.copyfileobj(src, out)
        actual = hashlib.sha256(archive.read_bytes()).hexdigest()
        if actual != sha256:
            raise RuntimeError(f"{name} has sha256 {actual}, expected {sha256}")
        tar = archive.with_suffix("")
        subprocess.run(["zstd", "-dqf", str(archive), "-o", str(tar)], check=True)
        subprocess.run(["tar", "-xf", str(tar), "-C", str(into)], check=True)
    return into / "sky130A"


def expected_sha256() -> str:
    """The checksum the apps accept."""
    found = re.search(r'expected_sha256: Some\(\s*"([0-9a-f]{64})"', PACK_SOURCE.read_text(encoding="utf-8"))
    if found is None:
        raise RuntimeError(f"no expected_sha256 in {PACK_SOURCE}")
    return found.group(1)


def main() -> int:
    parser = argparse.ArgumentParser(description="Build sky130-core-v1 opt-in PDK pack")
    parser.add_argument(
        "--pdk-root",
        type=Path,
        help="Path containing sky130A/ directory (alternative to --sky130-dir)",
    )
    parser.add_argument(
        "--sky130-dir",
        type=Path,
        help="Path directly to the sky130A/ PDK variant folder",
    )
    parser.add_argument(
        "--download",
        action="store_true",
        help="Fetch the pinned PDK files instead, and fail if the pack is not the one the apps expect",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path("dist/pdks"),
        help="Destination folder for sky130-core-v1.zip and sky130-core-v1.json",
    )
    args = parser.parse_args()
    if not args.download:
        return build(args)
    try:
        with tempfile.TemporaryDirectory() as tmp:
            args.sky130_dir = download_pdk(Path(tmp))
            status = build(args)
        expected = expected_sha256()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 1
    if status == 0:
        built = hashlib.sha256((args.out_dir / "sky130-core-v1.zip").read_bytes()).hexdigest()
        if built != expected:
            print(f"error: the apps expect sha256 {expected}", file=sys.stderr)
            return 1
    return status


def build(args: argparse.Namespace) -> int:
    sky130_dir = args.sky130_dir
    if sky130_dir is None and args.pdk_root is not None:
        sky130_dir = args.pdk_root / "sky130A"
    if sky130_dir is None or not sky130_dir.is_dir():
        print("error: provide --sky130-dir or --pdk-root pointing to an existing sky130A tree", file=sys.stderr)
        return 1

    entries = collect_files(sky130_dir)
    if not entries:
        print(f"error: no sky130_fd_pr / ngspice files found under {sky130_dir}", file=sys.stderr)
        return 1

    if not any(arcname.endswith("/LICENSE") for _, arcname in entries):
        print(f"error: no LICENSE file under {sky130_dir}; the pack may not ship without it", file=sys.stderr)
        return 1

    args.out_dir.mkdir(parents=True, exist_ok=True)
    zip_path = args.out_dir / "sky130-core-v1.zip"
    manifest_path = args.out_dir / "sky130-core-v1.json"

    symbol_count = 0
    model_count = 0
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for src, arcname in entries:
            # A fixed date and mode, so the same PDK files always give the same checksum.
            info = zipfile.ZipInfo(arcname, date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            zf.writestr(info, src.read_bytes(), compresslevel=9)
            lower = arcname.lower()
            if lower.endswith(".sym") or lower.endswith(".lsym"):
                symbol_count += 1
            elif lower.endswith((".spice", ".lib", ".inc", ".mod", ".cir")):
                model_count += 1

    raw = zip_path.read_bytes()
    sha256 = hashlib.sha256(raw).hexdigest()
    manifest = {
        "id": "sky130-core",
        "version": "1",
        "pdk_name": "sky130A",
        "license": "Apache-2.0",
        "archive": zip_path.name,
        "size_bytes": len(raw),
        "sha256": sha256,
        "symbol_count": symbol_count,
        "model_count": model_count,
    }
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(
        f"Built {zip_path} ({len(raw)} bytes, sha256={sha256}, "
        f"{symbol_count} symbols, {model_count} models)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
