#!/usr/bin/env python3
"""Download llama.cpp's prebuilt llama-server for the installer.

Usage: python scripts/fetch_llama.py windows|mac|linux

Puts each build in src-tauri/llama/<variant>/ with llama-server and the
libraries next to it, so the app can start it with no setup. Uses the GitHub
CLI (`gh`), which is preinstalled on GitHub's build machines.

LLAMA_CPP_TAG pins a release (for example b7000); otherwise the latest
release that has the binaries is used and its tag is written to src-tauri/llama/VERSION.
"""

import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEST = ROOT / "src-tauri" / "llama"
REPO = "ggml-org/llama.cpp"

# variant folder -> pattern for the release asset name
# (llama.cpp has shipped both .zip and .tar.gz archives over time)
ARCHIVE = r"\.(zip|tar\.gz)$"
VARIANTS = {
    "windows": {"win-vulkan": r"-bin-win-vulkan-x64" + ARCHIVE, "win-cpu": r"-bin-win-cpu-x64" + ARCHIVE},
    "mac": {"macos-arm64": r"-bin-macos-arm64" + ARCHIVE, "macos-x64": r"-bin-macos-x64" + ARCHIVE},
    "linux": {"linux-x64": r"-bin-ubuntu-x64" + ARCHIVE},
}


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout


def unpack(archive: Path, dest: Path) -> None:
    """Extract a .zip or .tar.gz, refusing entries that would land outside dest."""
    root = dest.resolve()

    def check(name: str) -> None:
        target = (dest / name).resolve()
        if target != root and root not in target.parents:
            sys.exit(f"Unsafe path in {archive.name}: {name}")

    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as z:
            links = []
            for member in z.infolist():
                check(member.filename)
                if stat.S_ISLNK(member.external_attr >> 16):
                    links.append(member)
            z.extractall(dest)
            # zipfile writes symlinks (common for .dylib/.so names) as small text files
            # holding the target; replace each with a copy of the file it points to.
            for member in links:
                path = dest / member.filename
                target = path.parent / z.read(member).decode()
                if not target.resolve().is_relative_to(root):
                    sys.exit(f"Unsafe link in {archive.name}: {member.filename}")
                path.unlink()
                shutil.copy2(target, path)
    else:
        with tarfile.open(archive, "r:gz") as t:
            for member in t.getmembers():
                check(member.name)
                if member.islnk() or member.issym():
                    check(str(Path(member.name).parent / member.linkname))
            t.extractall(dest, filter="data") if hasattr(tarfile, "data_filter") else t.extractall(dest)


def main() -> None:
    platform = sys.argv[1] if len(sys.argv) > 1 else ""
    if platform not in VARIANTS:
        sys.exit(f"usage: {sys.argv[0]} windows|mac|linux")

    patterns = VARIANTS[platform].values()
    pinned = os.environ.get("LLAMA_CPP_TAG")
    if pinned:
        releases = [json.loads(gh("api", f"repos/{REPO}/releases/tags/{pinned}"))]
    else:
        # The newest release does not always carry the prebuilt binaries (for example a
        # semver release that only holds a tag file), so take the newest one that does.
        releases = json.loads(gh("api", f"repos/{REPO}/releases?per_page=40"))
    tag, assets = None, []
    for rel in releases:
        if rel.get("draft"):
            continue
        names = [a["name"] for a in rel.get("assets", [])]
        if all(any(re.search(p, n) for n in names) for p in patterns):
            tag, assets = rel["tag_name"], names
            break
        print(f"skipping llama.cpp {rel['tag_name']}: no {platform} binaries", file=sys.stderr)
    if tag is None:
        sys.exit(f"No llama.cpp release among {[r['tag_name'] for r in releases]} has the {platform} binaries")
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
            unpack(Path(tmp) / asset, unpacked)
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
