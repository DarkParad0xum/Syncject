"""Writes the licences of all Rust packages built into the program to crates/gui/assets/LICENSES.txt.
Run it after every change to Cargo.lock, a test checks that.

    python tools/licenses.py

Where there is a choice, MIT applies, otherwise Apache-2.0. Frameject names the licences of its font and renderer itself.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = Path(os.environ["USERPROFILE"]) / ".cargo/bin/cargo.exe"
TARGET = "x86_64-pc-windows-msvc"
OWN = {"syncject-core", "syncject-app", "syncject-gui", "rclone-fake", "frameject"}


def built_in(meta):
    """Packages that end up in the program: no build or test dependencies."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, seen = [p["id"] for p in meta["packages"] if p["name"] == "syncject-gui"], set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((p for p in meta["packages"] if p["id"] in seen and p["name"] not in OWN), key=lambda p: (p["name"], p["version"]))


def texts(package):
    """Licence texts of a package, the simplest one if there is a choice."""
    folder = Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and re.match(r"(licen[sc]e|copying|unlicense|notice)", f.name, re.I))
    expression = package["license"] or ""
    if " AND " not in expression and len(files) > 1:
        for wanted in ("mit", "apache", "zlib", "bsl", "bsd"):
            hit = [f for f in files if wanted in f.name.lower()]
            if hit:
                files = hit[:1] + [f for f in files if f.name.lower().startswith("notice")]
                break
    files += sorted(folder.glob("fonts/*.txt"))  # fonts of egui
    return [f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip() for f in files]


def stamp():
    """Fingerprint of all packages in Cargo.lock, see the test in crates/gui/src/main.rs."""
    found = re.findall(r'^name = "(.+)"\nversion = "(.+)"', (ROOT / "Cargo.lock").read_text().replace("\r\n", "\n"), re.M)
    return hashlib.sha256("".join(f"{n} {v}\n" for n, v in found if n not in OWN).encode()).hexdigest()


def main():
    raw = subprocess.run([CARGO, "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET], cwd=ROOT, capture_output=True, check=True).stdout
    packages = built_in(json.loads(raw))
    groups, missing = defaultdict(list), []
    for p in packages:
        found = texts(p)
        if not found:
            missing.append(p)
        for t in found:
            groups[t].append(p)
    unknown = [p["name"] for p in missing if "Apache-2.0" not in (p["license"] or "") and p["name"] != "clipboard-win"]
    if unknown:
        sys.exit(f"No licence text: {', '.join(unknown)}")
    out = ["# Rust packages\n\nThese packages are built into the program, their texts follow below:"]
    out.append("\n".join(f"{p['name']} {p['version']}: {p['license']}, {p['repository'] or 'https://crates.io/crates/' + p['name']}" for p in packages))
    if missing:
        out.append("Without a license file of their own. Apache-2.0 applies, for clipboard-win BSL-1.0, the texts are below:\n\n" + "\n".join(f"{p['name']} {p['version']}" + (f", {', '.join(p['authors'])}" if p["authors"] else "") for p in missing))
    for text, users in sorted(groups.items(), key=lambda g: (-len(g[1]), g[1][0]["name"])):
        out.append("# " + ", ".join(sorted({p["name"] for p in users})) + "\n\n" + text)
    (ROOT / "crates/gui/assets/LICENSES.txt").write_text("\n\n".join(out) + "\n\n", encoding="utf-8", newline="\n")
    (ROOT / "tools/licenses.stamp").write_text(stamp() + "\n", newline="\n")
    print(f"{len(packages)} packages, {len(groups)} texts, without a file: {', '.join(p['name'] + ' (' + str(p['license']) + ')' for p in missing) or 'none'}")


if __name__ == "__main__":
    sys.exit(main())
