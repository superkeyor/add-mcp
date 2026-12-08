"""Exercise the compiled registration adapter with an empty home and local configs."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    catalog = Path(__file__).resolve().parents[1] / "clients.json"
    with tempfile.TemporaryDirectory() as temp:
        home = Path(temp)
        env = {**os.environ, **dict.fromkeys(("HOME","USERPROFILE","XDG_CACHE_HOME","LOCALAPPDATA","APPDATA"), temp),
               "HTTPS_PROXY": "http://127.0.0.1:1", "NO_PROXY": ""}
        cmd = [args.executable.resolve(), catalog, "fixture", "example", "mcp", "--"]
        def run(*options):
            return subprocess.run([*cmd, *options], text=True, capture_output=True, check=True,
                                  cwd=home, env=env, timeout=12)
        assert "cursor" in run("--list", "--offline").stdout
        path = home / ".cursor" / "mcp.json"
        snippet = json.loads(run("cursor","--print","--offline").stdout)
        assert not path.exists()
        assert "added" in run("cursor","--offline").stdout
        first = path.read_bytes()
        assert json.loads(first) == snippet
        second = run("cursor")
        assert "Using the offline list." in second.stderr and "configured" in second.stdout
        assert path.read_bytes() == first

if __name__ == "__main__":
    main()
