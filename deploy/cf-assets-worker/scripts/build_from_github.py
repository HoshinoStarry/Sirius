#!/usr/bin/env python3
"""
Streaming low-disk builder for Cloudflare Workers Static Assets from
GitHub Release ZIPs (or a local directory of those ZIPs for testing).

Processes one ZIP at a time and compares iOS ZIP entries on-the-fly against
staged Android files/chunks so peak disk usage stays ~24 GiB (fitting easily
inside standard GitHub Actions runners).
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from collections import defaultdict
from pathlib import Path

PLATFORM_KINDS = ("2d-assets", "3d-assets", "cri-assets")
SHARED_ZIP_MAP = {
    "notations.zip": "Notations",
    "scenes.zip": "scenes",
    "static-assets.zip": "static-assets",
}
EXCLUDED_FILES = {"catalog.json", "catalog.json.br", "catalog.hash"}
CF_HARD_FILE_LIMIT = 25 * 1024 * 1024
CF_MAX_FILES_PAID = 100_000


def natural_sort_key(name: str) -> list[object]:
    return [int(tok) if tok.isdigit() else tok.lower() for tok in re.split(r"(\d+)", name)]


def sanitize_zip_rel(raw_name: str) -> str | None:
    norm = raw_name.replace("\\", "/").lstrip("/")
    if not norm or norm.endswith("/") or "\0" in norm:
        return None
    parts = [p for p in norm.split("/") if p]
    if not parts or any(p in (".", "..") for p in parts):
        return None
    return "/".join(parts)


def is_excluded(rel: str) -> bool:
    return rel.rsplit("/", 1)[-1].lower() in EXCLUDED_FILES


def fetch_release_assets(repo: str, tag: str, token: str | None) -> dict[str, str]:
    api_url = f"https://api.github.com/repos/{repo}/releases/tags/{tag}"
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "sod-cf-assets-builder/1.0",
    }
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(api_url, headers=headers)
    with urllib.request.urlopen(req, timeout=60) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    assets: dict[str, str] = {}
    for item in data.get("assets", []):
        assets[item["name"]] = item["browser_download_url"]
    return assets


def download_zip(url: str, dest: Path, token: str | None) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        "curl",
        "-fsSL",
        "--retry",
        "5",
        "--retry-delay",
        "5",
        "--retry-all-errors",
        "-o",
        str(dest),
    ]
    if token:
        cmd.extend(["-H", f"Authorization: Bearer {token}"])
    cmd.append(url)
    subprocess.run(cmd, check=True)


def write_stream_or_chunks(
    src_stream,
    expected_size: int,
    canonical_rel: str,
    staging_root: Path,
    max_file_bytes: int,
    chunk_bytes: int,
    chunks_manifest: dict[str, dict],
) -> tuple[int, int]:
    """
    Streams a zip member into either a single staged file or `chunk_bytes` slices
    under `__chunks/`. Returns (actual_size, new_chunk_bytes).
    """
    if expected_size <= max_file_bytes:
        dst = staging_root / canonical_rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        written = 0
        with dst.open("wb") as out:
            while True:
                buf = src_stream.read(1024 * 1024)
                if not buf:
                    break
                out.write(buf)
                written += len(buf)
        if written <= max_file_bytes:
            return written, 0
        # Unexpectedly larger than header reported; fall back to chunking from dst
        tmp_path = dst.with_suffix(dst.suffix + ".tmp_rechunk")
        dst.rename(tmp_path)
        try:
            with tmp_path.open("rb") as fp:
                return _chunk_from_stream(
                    fp, canonical_rel, staging_root, chunk_bytes, chunks_manifest
                )
        finally:
            tmp_path.unlink(missing_ok=True)

    return _chunk_from_stream(
        src_stream, canonical_rel, staging_root, chunk_bytes, chunks_manifest
    )


def _chunk_from_stream(
    fp,
    canonical_rel: str,
    staging_root: Path,
    chunk_bytes: int,
    chunks_manifest: dict[str, dict],
) -> tuple[int, int]:
    prefix = hashlib.sha1(canonical_rel.encode("utf-8")).hexdigest()[:12]
    chunks_dir = staging_root / "__chunks"
    chunks_dir.mkdir(parents=True, exist_ok=True)

    count = 0
    total = 0
    while True:
        # Read up to chunk_bytes
        remaining = chunk_bytes
        parts: list[bytes] = []
        while remaining > 0:
            buf = fp.read(min(remaining, 1024 * 1024))
            if not buf:
                break
            parts.append(buf)
            remaining -= len(buf)
        if not parts:
            break
        chunk_data = b"".join(parts)
        (chunks_dir / f"{prefix}.{count:03d}").write_bytes(chunk_data)
        total += len(chunk_data)
        count += 1

    if count == 0:
        dst = staging_root / canonical_rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_bytes(b"")
        return 0, 0

    chunks_manifest[canonical_rel] = {
        "size": total,
        "chunkSize": chunk_bytes,
        "count": count,
        "prefix": prefix,
    }
    return total, total


class StagedReader:
    """Sequential reader over either a single staged file or its __chunks sequence."""

    def __init__(self, staging_root: Path, canonical_rel: str, chunk_entry: dict | None):
        self.staging_root = staging_root
        self.canonical_rel = canonical_rel
        self.chunk_entry = chunk_entry
        self._fp = None
        self._chunk_idx = 0

    def __enter__(self) -> "StagedReader":
        if self.chunk_entry is None:
            self._fp = (self.staging_root / self.canonical_rel).open("rb")
        return self

    def __exit__(self, exc_type, exc, tb) -> None:
        if self._fp is not None:
            self._fp.close()
            self._fp = None

    def read(self, n: int) -> bytes:
        if self.chunk_entry is None:
            assert self._fp is not None
            return self._fp.read(n)
        chunks_out: list[bytes] = []
        need = n
        while need > 0:
            if self._fp is None:
                if self._chunk_idx >= self.chunk_entry["count"]:
                    break
                cp = (
                    self.staging_root
                    / "__chunks"
                    / f"{self.chunk_entry['prefix']}.{self._chunk_idx:03d}"
                )
                self._fp = cp.open("rb")
                self._chunk_idx += 1
            data = self._fp.read(need)
            if not data:
                self._fp.close()
                self._fp = None
                continue
            chunks_out.append(data)
            need -= len(data)
        return b"".join(chunks_out)


def compare_staged_android_vs_zip_member(
    staging_root: Path,
    android_canonical: str,
    android_chunk_entry: dict | None,
    zf: zipfile.ZipFile,
    info: zipfile.ZipInfo,
    max_small_diffs: int = 16,
) -> tuple[str, list[tuple[int, int]]]:
    """
    Compares staged Android bytes against an iOS zip entry of the same size.
    Returns ("exact", []), ("plat1", [(off, 0x09)]), ("small", [...]), or ("diff", []).
    """
    diffs: list[tuple[int, int]] = []
    plat1_candidate_is_0d = False
    block_size = 256 * 1024
    offset = 0

    with (
        StagedReader(staging_root, android_canonical, android_chunk_entry) as fa,
        zf.open(info, "r") as fi,
    ):
        while True:
            ba = fa.read(block_size)
            bi = fi.read(block_size)
            if len(ba) != len(bi):
                return "diff", []
            if not ba:
                break
            if ba != bi:
                for i in range(len(ba)):
                    if ba[i] != bi[i]:
                        diffs.append((offset + i, bi[i]))
                        if len(diffs) == 1:
                            plat1_candidate_is_0d = ba[i] == 0x0D and bi[i] == 0x09
                        if len(diffs) > max_small_diffs:
                            return "diff", []
            offset += len(ba)

    if not diffs:
        return "exact", []
    if len(diffs) == 1 and plat1_candidate_is_0d:
        return "plat1", diffs
    return "small", diffs


def main() -> int:
    parser = argparse.ArgumentParser(description="Build CF Static Assets staging directly from GitHub Release ZIPs")
    parser.add_argument("--repo", default="Ryota537/asset-of-dreams")
    parser.add_argument("--tag", default="1.96.0-7")
    parser.add_argument("--staging", default="./staging")
    parser.add_argument("--manifest-out", default="./src/manifest.generated.ts")
    parser.add_argument("--work-dir", default="/tmp/sod-gh-work")
    parser.add_argument("--local-zips-dir", default="", help="Optional local folder of release ZIPs instead of downloading")
    parser.add_argument("--chunk-mb", type=int, default=20)
    parser.add_argument("--max-file-mb", type=int, default=24)
    args = parser.parse_args()

    staging_root = Path(args.staging).resolve()
    manifest_out = Path(args.manifest_out).resolve()
    work_dir = Path(args.work_dir).resolve()
    chunk_bytes = args.chunk_mb * 1024 * 1024
    max_file_bytes = args.max_file_mb * 1024 * 1024
    token = os.environ.get("GITHUB_TOKEN", "").strip() or None

    if staging_root.exists():
        shutil.rmtree(staging_root)
    staging_root.mkdir(parents=True, exist_ok=True)
    work_dir.mkdir(parents=True, exist_ok=True)

    local_zips = Path(args.local_zips_dir).resolve() if args.local_zips_dir else None
    if local_zips:
        zip_sources = {
            p.name: str(p) for p in local_zips.iterdir() if p.is_file() and p.name.endswith(".zip")
        }
    else:
        print(f"Fetching release asset index from {args.repo}@{args.tag}...")
        zip_sources = fetch_release_assets(args.repo, args.tag, token)
        print(f"Found {len(zip_sources)} release assets")

    def obtain_zip(name: str) -> tuple[Path, bool]:
        """Returns (path, should_delete_after)."""
        src = zip_sources[name]
        if local_zips:
            return Path(src), False
        dst = work_dir / name
        print(f"Downloading {name}...")
        download_zip(src, dst, token)
        return dst, True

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
    stats = defaultdict(int)
    logical_bytes = 0
    new_chunk_bytes = 0

    # 1) Shared ZIPs
    for zip_name, target_dir in SHARED_ZIP_MAP.items():
        if zip_name not in zip_sources:
            print(f"WARNING: shared zip {zip_name} not found in release; skipping")
            continue
        zpath, delete_after = obtain_zip(zip_name)
        try:
            with zipfile.ZipFile(zpath, "r") as zf:
                for info in zf.infolist():
                    if info.is_dir():
                        continue
                    rel = sanitize_zip_rel(info.filename)
                    if not rel or is_excluded(rel):
                        stats["excluded"] += 1
                        continue
                    canonical = f"{target_dir}/{rel}"
                    with zf.open(info, "r") as fp:
                        sz, cb = write_stream_or_chunks(
                            fp, info.file_size, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                        )
                    logical_bytes += sz
                    new_chunk_bytes += cb
                    stats["shared_files"] += 1
        finally:
            if delete_after:
                zpath.unlink(missing_ok=True)

    # 2) Platformed ZIPs (Android first, then iOS dedup against Android)
    for kind in PLATFORM_KINDS:
        android_zips = sorted(
            [n for n in zip_sources if n.startswith(f"{kind}-android-") and n.endswith(".zip")],
            key=natural_sort_key,
        )
        ios_zips = sorted(
            [n for n in zip_sources if n.startswith(f"{kind}-ios-") and n.endswith(".zip")],
            key=natural_sort_key,
        )

        android_sizes: dict[str, int] = {}
        for zname in android_zips:
            zpath, delete_after = obtain_zip(zname)
            try:
                with zipfile.ZipFile(zpath, "r") as zf:
                    for info in zf.infolist():
                        if info.is_dir():
                            continue
                        rel = sanitize_zip_rel(info.filename)
                        if not rel or is_excluded(rel):
                            stats["excluded"] += 1
                            continue
                        canonical = f"{kind}/android/{rel}"
                        with zf.open(info, "r") as fp:
                            sz, cb = write_stream_or_chunks(
                                fp, info.file_size, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                            )
                        android_sizes[rel] = sz
                        logical_bytes += sz
                        new_chunk_bytes += cb
                        stats["android_files"] += 1
            finally:
                if delete_after:
                    zpath.unlink(missing_ok=True)

        for zname in ios_zips:
            zpath, delete_after = obtain_zip(zname)
            try:
                with zipfile.ZipFile(zpath, "r") as zf:
                    for info in zf.infolist():
                        if info.is_dir():
                            continue
                        rel = sanitize_zip_rel(info.filename)
                        if not rel or is_excluded(rel):
                            stats["excluded"] += 1
                            continue

                        a_sz = android_sizes.get(rel)
                        if a_sz is not None and a_sz == info.file_size:
                            a_canonical = f"{kind}/android/{rel}"
                            a_chunk = chunks_manifest.get(a_canonical)
                            cmp_kind, diffs = compare_staged_android_vs_zip_member(
                                staging_root, a_canonical, a_chunk, zf, info
                            )
                            if cmp_kind == "exact":
                                didx, bname = get_dir_idx(kind, rel)
                                ios_exact[didx].append(bname)
                                stats["ios_exact"] += 1
                                continue
                            if cmp_kind == "plat1":
                                didx, bname = get_dir_idx(kind, rel)
                                ios_plat1[didx].append([bname, diffs[0][0]])
                                stats["ios_plat1"] += 1
                                continue
                            if cmp_kind == "small":
                                ios_small[f"{kind}/{rel}"] = [[off, val] for off, val in diffs]
                                stats["ios_small"] += 1
                                continue

                        canonical = f"{kind}/ios/{rel}"
                        with zf.open(info, "r") as fp:
                            sz, cb = write_stream_or_chunks(
                                fp, info.file_size, canonical, staging_root, max_file_bytes, chunk_bytes, chunks_manifest
                            )
                        logical_bytes += sz
                        new_chunk_bytes += cb
                        stats["ios_real_diff"] += 1
            finally:
                if delete_after:
                    zpath.unlink(missing_ok=True)

    # Sort dir entries deterministically
    for k in ios_exact:
        ios_exact[k].sort()
    for k in ios_plat1:
        ios_plat1[k].sort(key=lambda x: x[0])

    # Static _headers
    (staging_root / "_headers").write_text(
        "/*\n"
        "  Cache-Control: public, max-age=31536000, immutable\n"
        "  Content-Type: application/octet-stream\n"
        "  Access-Control-Allow-Origin: *\n",
        encoding="utf-8",
    )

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
        "// Auto-generated by scripts/build_from_github.py — do not edit manually.\n"
        f"export const MANIFEST: AssetManifest = {manifest_json};\n"
    )
    manifest_out.parent.mkdir(parents=True, exist_ok=True)
    manifest_out.write_text(ts_content, encoding="utf-8")

    # Verify Cloudflare limits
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

    print("=== GitHub Streaming Staging Summary ===")
    print(f"Excluded catalog files : {stats['excluded']}")
    print(f"Shared staged files    : {stats['shared_files']}")
    print(f"Android staged assets  : {stats['android_files']}")
    print(f"iOS exact aliases      : {stats['ios_exact']}")
    print(f"iOS 1-byte patches     : {stats['ios_plat1']}")
    print(f"iOS small patches      : {stats['ios_small']}")
    print(f"iOS real-diff staged   : {stats['ios_real_diff']}")
    print(f"Chunked logical files  : {len(chunks_manifest)}")
    print(f"Total staged files     : {actual_count} (limit: {CF_MAX_FILES_PAID})")
    print(f"Max staged file size   : {max_staged_sz} B ({max_staged_sz / 1048576:.2f} MiB, limit: 25.00 MiB) [{max_staged_name}]")
    print(f"Total staged size      : {logical_bytes / 1073741824:.3f} GiB (chunked bytes: {new_chunk_bytes / 1073741824:.3f} GiB)")
    print(f"Manifest TS size       : {len(ts_content) / 1024:.1f} KiB raw, {gz_size / 1024:.1f} KiB gzip")

    if actual_count >= CF_MAX_FILES_PAID:
        print(f"ERROR: staged file count {actual_count} >= {CF_MAX_FILES_PAID}", file=sys.stderr)
        return 2
    if max_staged_sz > CF_HARD_FILE_LIMIT:
        print(f"ERROR: max staged file size {max_staged_sz} > {CF_HARD_FILE_LIMIT}", file=sys.stderr)
        return 3
    if gz_size > 5 * 1024 * 1024:
        print(f"ERROR: gzipped manifest {gz_size} > 5 MiB", file=sys.stderr)
        return 4
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
