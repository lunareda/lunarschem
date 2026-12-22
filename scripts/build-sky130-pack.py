#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Package the opt-in SkyWater 130A (Apache-2.0) analog core subset into
`sky130-core-v1.zip` + `sky130-core-v1.json` for lazy Desktop and Web loading."""

import argparse
import hashlib
import json
from pathlib import Path
import sys
import zipfile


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
ALLOWED_EXTS = {".sym", ".fsym", ".spice", ".lib", ".inc", ".mod", ".cir", ".txt", ".md"}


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
        "--out-dir",
        type=Path,
        default=Path("dist/pdks"),
        help="Destination folder for sky130-core-v1.zip and sky130-core-v1.json",
    )
    args = parser.parse_args()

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
            if lower.endswith(".sym") or lower.endswith(".fsym"):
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
