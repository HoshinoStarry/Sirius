#!/usr/bin/env python3
"""
Syncs local UGC directories (`custom_charts`, `static_uploads`, `photos`) to the
Cloudflare Worker's `/_ugc` R2 management API (`sod-ugc`).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

UGC_CATEGORIES = ("custom_charts", "static_uploads", "photos")


def guess_content_type(key: str) -> str:
    lower = key.lower()
    if lower.endswith(".png"):
        return "image/png"
    if lower.endswith(".jpg") or lower.endswith(".jpeg"):
        return "image/jpeg"
    if lower.endswith(".webp"):
        return "image/webp"
    if lower.endswith(".svg"):
        return "image/svg+xml"
    if lower.endswith(".ico"):
        return "image/x-icon"
    if lower.endswith(".mp3"):
        return "audio/mpeg"
    if lower.endswith(".wav"):
        return "audio/wav"
    if lower.endswith(".json"):
        return "application/json; charset=utf-8"
    return "application/octet-stream"


def md5_hex(path: Path) -> str:
    h = hashlib.md5()
    with path.open("rb") as fp:
        while True:
            buf = fp.read(1024 * 1024)
            if not buf:
                break
            h.update(buf)
    return h.hexdigest()


def list_remote_objects(endpoint: str, token: str) -> dict[str, tuple[int, str]]:
    remote: dict[str, tuple[int, str]] = {}
    cursor: str | None = None
    while True:
        qs = f"?cursor={urllib.parse.quote(cursor)}" if cursor else ""
        req = urllib.request.Request(
            f"{endpoint}/_ugc{qs}",
            method="GET",
            headers={
                "Authorization": f"Bearer {token}",
                "User-Agent": "sod-ugc-sync/1.0",
            },
        )
        with urllib.request.urlopen(req, timeout=30) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        for obj in data.get("objects", []):
            etag = str(obj.get("etag", "")).strip('"')
            remote[obj["key"]] = (int(obj["size"]), etag)
        if not data.get("truncated"):
            break
        cursor = data.get("cursor")
        if not cursor:
            break
    return remote


def upload_file(endpoint: str, token: str, key: str, path: Path) -> tuple[int, str]:
    encoded_key = "/".join(urllib.parse.quote(seg, safe="") for seg in key.split("/"))
    url = f"{endpoint}/_ugc/{encoded_key}"
    data = path.read_bytes()
    req = urllib.request.Request(
        url,
        data=data,
        method="PUT",
        headers={
            "Authorization": f"Bearer {token}",
            "Content-Type": guess_content_type(key),
            "User-Agent": "sod-ugc-sync/1.0",
        },
    )
    with urllib.request.urlopen(req, timeout=120) as resp:
        res = json.loads(resp.read().decode("utf-8"))
    return int(res.get("size", len(data))), str(res.get("etag", ""))


def main() -> int:
    parser = argparse.ArgumentParser(description="Sync local UGC files to Cloudflare R2 via Worker API")
    parser.add_argument("--data-dir", default="/var/lib/server-of-dreams")
    parser.add_argument("--endpoint", default="https://assets.sirius.hoshino.games")
    parser.add_argument("--token-env", default="UGC_AUTH_TOKEN")
    parser.add_argument("--force", action="store_true")
    args = parser.parse_args()

    token = os.environ.get(args.token_env, "").strip()
    if not token:
        print(f"ERROR: env var {args.token_env} is empty or unset", file=sys.stderr)
        return 1

    data_dir = Path(args.data_dir).resolve()
    endpoint = args.endpoint.rstrip("/")

    local_files: list[tuple[str, Path]] = []
    for cat in UGC_CATEGORIES:
        cat_dir = data_dir / cat
        if not cat_dir.is_dir():
            continue
        for r, _, fs in os.walk(cat_dir):
            for fn in sorted(fs):
                p = Path(r) / fn
                if p.is_file():
                    rel = p.relative_to(cat_dir).as_posix()
                    local_files.append((f"{cat}/{rel}", p))

    print(f"Found {len(local_files)} local UGC files under {data_dir}")
    remote = list_remote_objects(endpoint, token)
    print(f"Found {len(remote)} existing objects in R2 bucket")

    uploaded = 0
    skipped = 0
    total_bytes = 0

    for key, path in local_files:
        sz = path.stat().st_size
        total_bytes += sz
        if not args.force and key in remote:
            r_sz, r_etag = remote[key]
            if r_sz == sz and (r_etag == md5_hex(path) or not r_etag):
                skipped += 1
                continue
        try:
            up_sz, _ = upload_file(endpoint, token, key, path)
            uploaded += 1
            if up_sz != sz:
                print(f"WARNING: size mismatch for {key}: local={sz} remote={up_sz}", file=sys.stderr)
        except urllib.error.HTTPError as exc:
            print(f"ERROR uploading {key}: HTTP {exc.code} {exc.read().decode('utf-8', 'replace')}", file=sys.stderr)
            return 2

    # Final remote verification
    remote_after = list_remote_objects(endpoint, token)
    missing = [k for k, _ in local_files if k not in remote_after]
    print(
        f"SYNC COMPLETE: local={len(local_files)} ({total_bytes / 1048576:.2f} MiB), "
        f"uploaded={uploaded}, skipped={skipped}, remote_total={len(remote_after)}, missing={len(missing)}"
    )
    if missing:
        print(f"ERROR: missing keys in R2: {missing[:10]}", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
