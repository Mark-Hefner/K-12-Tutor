#!/usr/bin/env python3
"""Download llama.cpp's prebuilt llama-server for the installer.

Usage: python scripts/fetch_llama.py windows|mac|linux

Puts each build in src-tauri/llama/<variant>/ with llama-server and the
libraries next to it, so the app can start it with no setup. Uses the GitHub
CLI (`gh`), which is preinstalled on GitHub's build machines.

LLAMA_CPP_TAG pins a release (for example b7000); otherwise the latest
release is used and its tag is written to src-tauri/llama/VERSION.
"""

import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEST = ROOT / "src-tauri" / "llama"
REPO = "ggml-org/llama.cpp"

# variant folder -> pattern for the release asset name
VARIANTS = {
    "windows": {"win-vulkan": r"-bin-win-vulkan-x64\.zip$", "win-cpu": r"-bin-win-cpu-x64\.zip$"},
    "mac": {"macos-arm64": r"-bin-macos-arm64\.zip$", "macos-x64": r"-bin-macos-x64\.zip$"},
    "linux": {"linux-x64": r"-bin-ubuntu-x64\.zip$"},
}


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout


def main() -> None:
    platform = sys.argv[1] if len(sys.argv) > 1 else ""
    if platform not in VARIANTS:
        sys.exit(f"usage: {sys.argv[0]} windows|mac|linux")

    tag = os.environ.get("LLAMA_CPP_TAG") or json.loads(
        gh("release", "view", "--repo", REPO, "--json", "tagName")
    )["tagName"]
    assets = [a["name"] for a in json.loads(gh("release", "view", tag, "--repo", REPO, "--json", "assets"))["assets"]]
    print(f"llama.cpp {tag}")

    DEST.mkdir(parents=True, exist_ok=True)
    for variant, pattern in VARIANTS[platform].items():
        matches = [a for a in assets if re.search(pattern, a)]
        if not matches:
            sys.exit(f"No asset matching {pattern} in llama.cpp {tag}. Assets: {assets}")
        asset = matches[0]
        with tempfile.TemporaryDirectory() as tmp:
            gh("release", "download", tag, "--repo", REPO, "--pattern", asset, "--dir", tmp)
            unpacked = Path(tmp) / "unpacked"
            with zipfile.ZipFile(Path(tmp) / asset) as z:
                for member in z.infolist():
                    target = (unpacked / member.filename).resolve()
                    if not str(target).startswith(str(unpacked.resolve())):
                        sys.exit(f"Unsafe path in {asset}: {member.filename}")
                z.extractall(unpacked)
            exe = "llama-server.exe" if platform == "windows" else "llama-server"
            found = list(unpacked.rglob(exe))
            if not found:
                sys.exit(f"{exe} not found in {asset}")
            src_dir = found[0].parent
            out = DEST / variant
            if out.exists():
                shutil.rmtree(out)
            # Keep llama-server and the libraries it loads; leave the other tools out.
            out.mkdir(parents=True)
            for f in src_dir.iterdir():
                name = f.name.lower()
                keep = f.name == exe or name.endswith((".dll", ".dylib", ".so")) or ".so." in name or name in ("license", "license.txt")
                if f.is_file() and keep:
                    shutil.copy2(f, out / f.name)
            server = out / exe
            server.chmod(server.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
            print(f"  {variant}: {asset} -> {out} ({len(list(out.iterdir()))} files)")
    (DEST / "VERSION").write_text(tag + "\n")


if __name__ == "__main__":
    main()
