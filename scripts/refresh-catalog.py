"""Bundle the latest verified add-mcp snapshot in a release, once for all targets."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
from urllib.request import urlopen

BASE = "https://raw.githubusercontent.com/superkeyor/add-mcp/main/"

def fetch(path):
    with urlopen(BASE + path, timeout=20) as response:
        data = response.read(2 * 1024 * 1024 + 1)
    if len(data) > 2 * 1024 * 1024:
        raise ValueError("oversized catalog")
    return data

def save(path, data):
    if path.exists() and path.read_bytes() == data:
        return
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        temp.write(data)
    os.replace(temp.name, path)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    dest = parser.parse_args().directory
    manifest = json.loads(fetch("latest.json"))
    digest = manifest["sha256"]
    if manifest["schema"] != 1 or not re.fullmatch("[0-9a-f]{64}", digest):
        raise ValueError("unsupported catalog manifest")
    data = fetch("snapshots/" + digest + ".json")
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("catalog checksum mismatch")
    catalog = json.loads(data)
    if catalog["schema"] != 1 or catalog["upstream"] != manifest["upstream"] or not all(
            catalog["platforms"].get(platform) for platform in ("darwin", "windows", "linux")):
        raise ValueError("invalid catalog")
    dest.mkdir(parents=True, exist_ok=True)
    save(dest / "clients.json", data)
    save(dest / "clients.lock.json", (json.dumps(manifest, indent=2) + "\n").encode())
    print(f"Bundled add-mcp {manifest['upstream']} ({digest})")

if __name__ == "__main__":
    main()
