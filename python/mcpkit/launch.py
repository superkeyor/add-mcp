"""How MCP clients start a Python tool's server: the launch command that setup mcp writes into their configs."""
import json
from importlib import metadata
from pathlib import Path
import shutil
import sys
from urllib.parse import urlsplit
from urllib.request import url2pathname


def launcher(package, script=None, args=("mcp",)):
    """From uvx, the newest release on PyPI at every start (-q keeps uv's own messages off the server's stderr); from
    a checkout run through uvx, that checkout; from an install (uv tool install, pip), its stable interpreter running
    package.cli. script is the console script's name (default: package)."""
    script = script or package
    if any(part.startswith("archive-v") for part in Path(sys.prefix).resolve().parts):
        uvx = shutil.which("uvx")
        if uvx:
            origin = json.loads(metadata.distribution(package).read_text("direct_url.json") or "{}")
            url = urlsplit(origin.get("url", ""))
            if url.scheme == "file" and Path(url2pathname(url.path)).is_dir():
                return [uvx, "--from", url2pathname(url.path), script, *args]
            if script == package:
                return [uvx, "-q", f"{package}@latest", *args]
            return [uvx, "-q", "--from", f"{package}@latest", script, *args]
    return [sys.executable, "-m", f"{package}.cli", *args]
