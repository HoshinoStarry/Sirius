#!/usr/bin/env python3
"""
Builds a deduplicated Cloudflare Workers Static Assets staging directory and
a compact TypeScript manifest (`manifest.generated.ts`) from an unpacked
Sirius/Server-of-Dreams assets tree.
"""

from __future__ import annotations

import argparse
import errno
import gzip
import hashlib
import json
import os
import shutil
import sys
from collections import defaultdict
from pathlib import Path

PLATFORM_KINDS = ("2d-assets", "3d-assets", "cri-assets")
SHARED_KINDS = ("static-assets", "Notations", "scenes")
EXCLUDED_FILES = {"catalog.json", "catalog.json.br", "catalog.hash"}
CF_HARD_FILE_LIMIT = 25 * 1024 * 1024
CF_MAX_FILES_PAID = 100_000


def link_or_copy(src: Path, dst: Path) -> bool:
    """Creates a hardlink from `src` to `dst` (returns True if hardlinked, False if copied)."""
    dst.parent.mkdir(parents=True, exist_ok=True)
    if dst.exists():
        dst.unlink()
    try:
        os.link(src, dst)
        return True
    except OSError as exc:
        if exc.errno != errno.EXDEV:
            raise
        shutil.copy2(src, dst)
        return False


def stage_file_or_chunk(
    src: Path,
    canonical_rel: str,
    staging_root: Path,
    max_file_bytes: int,
    chunk_bytes: int,
    chunks_manifest: dict[str, dict],
) -> tuple[int, int, int]:
    """
    Stages `src` either as a single hardlinked file or as `chunk_bytes` slices
    under `__chunks/`. Returns (staged_file_count, logical_bytes, new_chunk_bytes).
    """
    sz = src.stat().st_size
    if sz <= max_file_bytes:
        dst = staging_root / canonical_rel
        link_or_copy(src, dst)
        return 1, sz, 0

    prefix = hashlib.sha1(canonical_rel.encode("utf-8")).hexdigest()[:12]
    chunks_dir = staging_root / "__chunks"
    chunks_dir.mkdir(parents=True, exist_ok=True)

    count = 0
    written = 0
    with src.open("rb") as fp:
        while True:
            buf = fp.read(chunk_bytes)
            if not buf:
                break
            chunk_path = chunks_dir / f"{prefix}.{count:03d}"
            chunk_path.write_bytes(buf)
            written += len(buf)
            count += 1

    if count == 0:
        # Empty file edge case
        dst = staging_root / canonical_rel
        link_or_copy(src, dst)
        return 1, 0, 0

    chunks_manifest[canonical_rel] = {
        "size": sz,
        "chunkSize": chunk_bytes,
        "count": count,
        "prefix": prefix,
    }
    return count, sz, written


def compare_same_size_files(pa: Path, pi: Path, max_small_diffs: int = 16) -> tuple[str, list[tuple[int, int]]]:
    """
    Compares two equal-sized files `pa` (Android) and `pi` (iOS).
    Returns:
      - ("exact", []) if byte-identical
      - ("plat1", [(offset, 0x09)]) if exactly 1 byte differs and it is 0x0d -> 0x09
      - ("small", [(offset, ios_byte), ...]) if <= max_small_diffs bytes differ
      - ("diff", []) otherwise
    """
    diffs: list[tuple[int, int]] = []
    block_size = 256 * 1024
    offset = 0
    with pa.open("rb") as fa, pi.open("rb") as fi:
        while True:
            ba = fa.read(block_size)
            bi = fi.read(block_size)
            if not ba and not bi:
                break
            if ba != bi:
                for i in range(len(ba)):
                    if ba[i] != bi[i]:
                        diffs.append((offset + i, bi[i]))
                        if len(diffs) > max_small_diffs:
                            return "diff", []
            offset += len(ba)

    if not diffs:
        return "exact", []
    if len(diffs) == 1:
        off, val = diffs[0]
        with pa.open("rb") as fa:
            fa.seek(off)
            if fa.read(1) == b"\x0d" and val == 0x09:
                return "plat1", diffs
    return "small", diffs


def main() -> int:
    parser = argparse.ArgumentParser(description="Build Cloudflare Static Assets staging directory")
    parser.add_argument("--source", default="/opt/server-of-dreams/_data/assets")
    parser.add_argument("--staging", default="/opt/cf-assets-worker/staging")
    parser.add_argument("--manifest-out", default="/opt/cf-assets-worker/src/manifest.generated.ts")
    parser.add_argument("--chunk-mb", type=int, default=20)
    parser.add_argument("--max-file-mb", type=int, default=24)
    args = parser.parse_args()

    source_root = Path(args.source).resolve()
    staging_root = Path(args.staging).resolve()
    manifest_out = Path(args.manifest_out).resolve()
    chunk_bytes = args.chunk_mb * 1024 * 1024
    max_file_bytes = args.max_file_mb * 1024 * 1024

    if not source_root.is_dir():
        print(f"ERROR: source directory not found: {source_root}", file=sys.stderr)
        return 1

    if staging_root.exists():
        print(f"Cleaning existing staging directory: {staging_root}")
        shutil.rmtree(staging_root)
    staging_root.mkdir(parents=True, exist_ok=True)

    dir_index_map: dict[str, int] = {}
    dirs_list: list[str] = []

    def get_dir_idx(kind: str, rel: str) -> tuple[int, str]:
        if "/" in rel:
            subdir, fn = rel.rsplit("/", 1)
            key = f"{kind}/{subdir}"
        else:
            fn = rel
            key = kind
        idx = dir_index_map.get(key)
        if idx is None:
            idx = len(dirs_list)
            dir_index_map[key] = idx
            dirs_list.append(key)
        return idx, fn

    ios_exact: dict[int, list[str]] = defaultdict(list)
    ios_plat1: dict[int, list[list]] = defaultdict(list)
    ios_small: dict[str, list[list[int]]] = {}
    chunks_manifest: dict[str, dict] = {}

    staged_files = 0
    staged_bytes = 0
    chunk_disk_bytes = 0
    excluded_count = 0

    # 1) Shared categories
    for shared in SHARED_KINDS:
        src_dir = source_root / shared
        if not src_dir.is_dir():
            continue
        for r, _, fs in os.walk(src_dir):
            for fn in sorted(fs):
                if fn.lower() in EXCLUDED_FILES:
                    excluded_count += 1
                    continue
                p = Path(r) / fn
                rel = p.relative_to(src_dir).as_posix()
                canonical = f"{shared}/{rel}"
                fc, lb, cb = stage_file_or_chunk(
                    p, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                )
                staged_files += fc
                staged_bytes += lb
                chunk_disk_bytes += cb

    # 2) Platformed categories
    stats = defaultdict(int)
    for kind in PLATFORM_KINDS:
        a_dir = source_root / kind / "android"
        i_dir = source_root / kind / "ios"
        if not a_dir.is_dir() and not i_dir.is_dir():
            continue

        a_rels: dict[str, Path] = {}
        if a_dir.is_dir():
            for r, _, fs in os.walk(a_dir):
                for fn in sorted(fs):
                    if fn.lower() in EXCLUDED_FILES:
                        excluded_count += 1
                        continue
                    p = Path(r) / fn
                    rel = p.relative_to(a_dir).as_posix()
                    a_rels[rel] = p
                    canonical = f"{kind}/android/{rel}"
                    fc, lb, cb = stage_file_or_chunk(
                        p, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                    )
                    staged_files += fc
                    staged_bytes += lb
                    chunk_disk_bytes += cb
                    stats["android_files"] += 1

        if i_dir.is_dir():
            for r, _, fs in os.walk(i_dir):
                for fn in sorted(fs):
                    if fn.lower() in EXCLUDED_FILES:
                        excluded_count += 1
                        continue
                    pi = Path(r) / fn
                    rel = pi.relative_to(i_dir).as_posix()
                    pa = a_rels.get(rel)

                    if pa is not None and pa.stat().st_size == pi.stat().st_size:
                        kind_cmp, diffs = compare_same_size_files(pa, pi)
                        if kind_cmp == "exact":
                            didx, bname = get_dir_idx(kind, rel)
                            ios_exact[didx].append(bname)
                            stats["ios_exact"] += 1
                            continue
                        if kind_cmp == "plat1":
                            didx, bname = get_dir_idx(kind, rel)
                            ios_plat1[didx].append([bname, diffs[0][0]])
                            stats["ios_plat1"] += 1
                            continue
                        if kind_cmp == "small":
                            ios_small[f"{kind}/{rel}"] = [[off, val] for off, val in diffs]
                            stats["ios_small"] += 1
                            continue

                    canonical = f"{kind}/ios/{rel}"
                    fc, lb, cb = stage_file_or_chunk(
                        pi, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                    )
                    staged_files += fc
                    staged_bytes += lb
                    chunk_disk_bytes += cb
                    stats["ios_real_diff"] += 1

    # Write static _headers file
    headers_path = staging_root / "_headers"
    headers_path.write_text(
        "/*\n"
        "  Cache-Control: public, max-age=31536000, immutable\n"
        "  Content-Type: application/octet-stream\n"
        "  Access-Control-Allow-Origin: *\n",
        encoding="utf-8",
    )
    staged_files += 1

    manifest_obj = {
        "dirs": dirs_list,
        "iosExact": {str(k): v for k, v in sorted(ios_exact.items())},
        "iosPlat1": {str(k): v for k, v in sorted(ios_plat1.items())},
        "iosSmall": dict(sorted(ios_small.items())),
        "chunks": dict(sorted(chunks_manifest.items())),
    }

    manifest_json = json.dumps(manifest_obj, separators=(",", ":"), ensure_ascii=False)
    ts_content = (
        'import type { AssetManifest } from "./manifest.ts";\n\n'
        "// Auto-generated by scripts/build_staging.py — do not edit manually.\n"
        f"export const MANIFEST: AssetManifest = {manifest_json};\n"
    )
    manifest_out.parent.mkdir(parents=True, exist_ok=True)
    manifest_out.write_text(ts_content, encoding="utf-8")

    # Verify constraints directly on staged filesystem
    actual_count = 0
    max_staged_sz = 0
    max_staged_name = ""
    for r, _, fs in os.walk(staging_root):
        for fn in fs:
            p = Path(r) / fn
            sz = p.stat().st_size
            actual_count += 1
            if sz > max_staged_sz:
                max_staged_sz = sz
                max_staged_name = p.relative_to(staging_root).as_posix()

    gz_size = len(gzip.compress(ts_content.encode("utf-8"), compresslevel=9))

    print("=== Staging Build Summary ===")
    print(f"Excluded catalog files : {excluded_count}")
    print(f"Android staged assets  : {stats['android_files']}")
    print(f"iOS exact aliases      : {stats['ios_exact']}")
    print(f"iOS 1-byte patches     : {stats['ios_plat1']}")
    print(f"iOS small patches      : {stats['ios_small']}")
    print(f"iOS real-diff staged   : {stats['ios_real_diff']}")
    print(f"Chunked logical files  : {len(chunks_manifest)}")
    print(f"Total staged files     : {actual_count} (limit: {CF_MAX_FILES_PAID})")
    print(f"Max staged file size   : {max_staged_sz} B ({max_staged_sz / 1048576:.2f} MiB, limit: 25.00 MiB) [{max_staged_name}]")
    print(f"Logical staged size    : {staged_bytes / 1073741824:.3f} GiB")
    print(f"New chunk bytes on disk: {chunk_disk_bytes / 1073741824:.3f} GiB")
    print(f"Manifest TS size       : {len(ts_content) / 1024:.1f} KiB raw, {gz_size / 1024:.1f} KiB gzip")

    if actual_count >= CF_MAX_FILES_PAID:
        print(f"ERROR: staged file count {actual_count} >= {CF_MAX_FILES_PAID}", file=sys.stderr)
        return 2
    if max_staged_sz > CF_HARD_FILE_LIMIT:
        print(f"ERROR: max staged file size {max_staged_sz} > {CF_HARD_FILE_LIMIT}", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
