#!/usr/bin/env python3
"""
Exhaustively verifies every non-catalog file in `--source` against the staged
directory and `manifest.generated.ts`, reconstructing bytes identically to the
Cloudflare Worker and asserting SHA-256 parity.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from pathlib import Path

PLATFORM_KINDS = ("2d-assets", "3d-assets", "cri-assets")
SHARED_KINDS = ("static-assets", "Notations", "scenes")
EXCLUDED_FILES = {"catalog.json", "catalog.json.br", "catalog.hash"}
CF_HARD_FILE_LIMIT = 25 * 1024 * 1024
CF_MAX_FILES_PAID = 100_000


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fp:
        while True:
            buf = fp.read(1024 * 1024)
            if not buf:
                break
            h.update(buf)
    return h.hexdigest()


def load_manifest(manifest_ts: Path) -> dict:
    raw = manifest_ts.read_text(encoding="utf-8")
    marker = "export const MANIFEST: AssetManifest ="
    idx = raw.find(marker)
    if idx == -1:
        raise RuntimeError(f"Could not find MANIFEST assignment in {manifest_ts}")
    json_part = raw[idx + len(marker) :].strip()
    if json_part.endswith(";"):
        json_part = json_part[:-1]
    return json.loads(json_part)


def reconstruct_sha256(
    staging_root: Path,
    target_path: str,
    patches: list[tuple[int, int]],
    chunks_map: dict[str, dict],
) -> str:
    patches_sorted = sorted(patches, key=lambda x: x[0])
    h = hashlib.sha256()

    chunk_entry = chunks_map.get(target_path)
    if chunk_entry is not None:
        cursor = 0
        p_idx = 0
        for c_i in range(chunk_entry["count"]):
            cp = staging_root / "__chunks" / f"{chunk_entry['prefix']}.{c_i:03d}"
            data = bytearray(cp.read_bytes())
            end = cursor + len(data)
            while p_idx < len(patches_sorted) and patches_sorted[p_idx][0] < end:
                off, val = patches_sorted[p_idx]
                if off >= cursor:
                    data[off - cursor] = val
                p_idx += 1
            h.update(data)
            cursor = end
        return h.hexdigest()

    fp = staging_root / target_path
    if not fp.is_file():
        raise FileNotFoundError(f"Missing staged file: {fp}")
    if not patches_sorted:
        return sha256_file(fp)

    data = bytearray(fp.read_bytes())
    for off, val in patches_sorted:
        data[off] = val
    h.update(data)
    return h.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify staged Cloudflare assets against source")
    parser.add_argument("--source", default="/opt/server-of-dreams/_data/assets")
    parser.add_argument("--staging", default="/opt/cf-assets-worker/staging")
    parser.add_argument("--manifest", default="/opt/cf-assets-worker/src/manifest.generated.ts")
    args = parser.parse_args()

    source_root = Path(args.source).resolve()
    staging_root = Path(args.staging).resolve()
    manifest = load_manifest(Path(args.manifest).resolve())

    # Check staging limits first
    staged_count = 0
    max_sz = 0
    for r, _, fs in os.walk(staging_root):
        for fn in fs:
            staged_count += 1
            sz = (Path(r) / fn).stat().st_size
            if sz > max_sz:
                max_sz = sz
    if staged_count >= CF_MAX_FILES_PAID:
        print(f"FAIL: staged file count {staged_count} >= {CF_MAX_FILES_PAID}", file=sys.stderr)
        return 2
    if max_sz > CF_HARD_FILE_LIMIT:
        print(f"FAIL: max staged file size {max_sz} > {CF_HARD_FILE_LIMIT}", file=sys.stderr)
        return 3

    # Build lookup tables matching src/manifest.ts
    dirs = manifest["dirs"]
    exact_map: dict[str, str] = {}
    for didx_s, files in manifest["iosExact"].items():
        d = dirs[int(didx_s)]
        kind, subdir = d.split("/", 1) if "/" in d else (d, "")
        for fn in files:
            rel = f"{subdir}/{fn}" if subdir else fn
            exact_map[f"{kind}/{rel}"] = f"{kind}/android/{rel}"

    plat1_map: dict[str, tuple[str, int]] = {}
    for didx_s, entries in manifest["iosPlat1"].items():
        d = dirs[int(didx_s)]
        kind, subdir = d.split("/", 1) if "/" in d else (d, "")
        for fn, off in entries:
            rel = f"{subdir}/{fn}" if subdir else fn
            plat1_map[f"{kind}/{rel}"] = (f"{kind}/android/{rel}", int(off))

    small_map: dict[str, tuple[str, list[tuple[int, int]]]] = {}
    for ios_key, plist in manifest["iosSmall"].items():
        kind, rel = ios_key.split("/", 1)
        small_map[ios_key] = (f"{kind}/android/{rel}", [(int(o), int(v)) for o, v in plist])

    chunks_map: dict[str, dict] = manifest["chunks"]

    checked = 0
    mismatches = 0

    for shared in SHARED_KINDS:
        sdir = source_root / shared
        if not sdir.is_dir():
            continue
        for r, _, fs in os.walk(sdir):
            for fn in fs:
                if fn.lower() in EXCLUDED_FILES:
                    continue
                p = Path(r) / fn
                rel = p.relative_to(sdir).as_posix()
                target = f"{shared}/{rel}"
                expected = sha256_file(p)
                actual = reconstruct_sha256(staging_root, target, [], chunks_map)
                checked += 1
                if expected != actual:
                    print(f"MISMATCH {target}: expected={expected} actual={actual}", file=sys.stderr)
                    mismatches += 1

    for kind in PLATFORM_KINDS:
        for plat in ("android", "ios"):
            pdir = source_root / kind / plat
            if not pdir.is_dir():
                continue
            for r, _, fs in os.walk(pdir):
                for fn in fs:
                    if fn.lower() in EXCLUDED_FILES:
                        continue
                    p = Path(r) / fn
                    rel = p.relative_to(pdir).as_posix()
                    patches: list[tuple[int, int]] = []
                    target = f"{kind}/{plat}/{rel}"
                    if plat == "ios":
                        ios_key = f"{kind}/{rel}"
                        if ios_key in exact_map:
                            target = exact_map[ios_key]
                        elif ios_key in plat1_map:
                            target, off = plat1_map[ios_key]
                            patches = [(off, 0x09)]
                        elif ios_key in small_map:
                            target, patches = small_map[ios_key]
                    expected = sha256_file(p)
                    actual = reconstruct_sha256(staging_root, target, patches, chunks_map)
                    checked += 1
                    if expected != actual:
                        print(f"MISMATCH {kind}/{plat}/{rel}: expected={expected} actual={actual}", file=sys.stderr)
                        mismatches += 1
                    if checked % 10000 == 0:
                        print(f"Verified {checked} files (mismatches={mismatches})...")

    print(f"VERIFICATION COMPLETE: checked={checked} files, staged_files={staged_count}, max_staged_bytes={max_sz}, mismatches={mismatches}")
    return 0 if mismatches == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
