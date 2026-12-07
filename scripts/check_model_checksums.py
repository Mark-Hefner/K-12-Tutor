#!/usr/bin/env python3
"""Fail if a download_url/sha256 pair in models/models.json does not match
what Hugging Face reports for that file, so a typo can never ship and make
every first-run download fail its integrity check."""

import json
import re
import sys
import urllib.request
from pathlib import Path

manifest = json.loads((Path(__file__).resolve().parent.parent / "models" / "models.json").read_text())
seen = set()
ok = True
for tier, m in manifest["tiers"].items():
    url, sha = m.get("download_url"), m.get("sha256")
    if not url or (url, sha) in seen:
        continue
    seen.add((url, sha))
    match = re.match(r"https://huggingface\.co/([^/]+/[^/]+)/resolve/([^/]+)/(.+)$", url)
    if not match:
        print(f"{tier}: not a Hugging Face file URL: {url}")
        ok = False
        continue
    repo, rev, path = match.groups()
    api = f"https://huggingface.co/api/models/{repo}/tree/{rev}"
    with urllib.request.urlopen(api, timeout=60) as r:
        files = {f["path"]: f for f in json.load(r)}
    info = files.get(path)
    real = (info or {}).get("lfs", {}).get("oid")
    if real != sha:
        print(f"{tier}: {path} checksum mismatch: manifest {sha}, Hugging Face {real}")
        ok = False
    else:
        size = info["lfs"].get("size") or info.get("size")
        print(f"{tier}: {path} OK ({size} bytes)")
sys.exit(0 if ok else 1)
