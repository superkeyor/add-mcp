#!/usr/bin/env python3
"""Copy mcpkit's Python package, catalog and attribution into a Python tool."""
import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "python" / "mcpkit"
REPO = "https://github.com/superkeyor/mcpkit"

HELP = """\
Copy mcpkit's Python package, catalog and attribution into a Python tool.

Usage:
    vendor.py DEST
    DEST        the tool's package folder to own, e.g. vba/_mcpkit
    -h, --help  show this help

Notes:
    1. DEST gets the modules, usage/*.txt, clients.json, THIRD-PARTY.txt and UPSTREAM
       (the source commit, marked dirty when the checkout has uncommitted changes).
    2. Only files that differ are written, and files mcpkit no longer has are removed,
       so a second run changes nothing.
    3. The vendored code imports only relative to itself, so any package name works.

Example:
    python3 ../mcpkit/scripts/vendor.py vba/_mcpkit
"""


def wanted():
    """Map of DEST-relative path to bytes."""
    files = {p.relative_to(PACKAGE).as_posix(): p.read_bytes()
             for p in sorted(PACKAGE.rglob("*")) if p.is_file() and "__pycache__" not in p.parts}
    for name in ("clients.json", "THIRD-PARTY.txt"):
        files[name] = (ROOT / name).read_bytes()
    commit = git("rev-parse", "HEAD")
    dirty = " dirty" if git("status", "--porcelain") else ""
    files["UPSTREAM"] = f"{REPO}/tree/{commit}/python/mcpkit{dirty}\n".encode()
    return files


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, check=True).stdout.strip()


def main(argv=None):
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument("dest", nargs="?", type=Path)
    parser.add_argument("-h", "--help", action="store_true")
    args = parser.parse_args(argv)
    if args.help or args.dest is None:
        print(HELP, end="")
        return 0
    dest = args.dest.resolve()
    if dest == PACKAGE.resolve() or PACKAGE.resolve() in dest.parents:
        sys.exit("vendor.py: DEST must be outside mcpkit's own package")
    files = wanted()
    changed = []
    for rel, data in files.items():
        path = dest / rel
        if not path.is_file() or path.read_bytes() != data:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            changed.append(rel)
    if dest.is_dir():
        for path in sorted(dest.rglob("*"), reverse=True):
            rel = path.relative_to(dest).as_posix()
            if "__pycache__" in path.parts:
                continue
            if path.is_file() and rel not in files:
                path.unlink()
                changed.append(f"{rel} (removed)")
            elif path.is_dir() and not any(path.iterdir()):
                path.rmdir()
    print(f"vendor.py: {len(changed)} file(s) changed in {dest}" + "".join(f"\n    {c}" for c in changed))
    return 0


if __name__ == "__main__":
    sys.exit(main())
