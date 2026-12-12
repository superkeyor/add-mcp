import io
import json

import pytest

from mcptemplate import cli
from mcptemplate.mcp import SERVER


@pytest.mark.parametrize("args, code, want", [
    ("hello Ada", 0, "hello, Ada\n"),
    ("hello a b", 2, ""),
    ("help hello", 0, "Greet"),
    ("hello --help", 0, "Greet"),
    ("help guide start", 0, "## start: "),
    ("help doctor", 0, "mcptemplate doctor"),
    ("help setup", 0, "mcptemplate setup [engine | mcp]"),
    ("help uninstall", 0, "mcptemplate uninstall [engine | mcp]"),
    ("mcp add", 2, ""),
    ("version", 0, "mcptemplate "),
    ("nope", 2, ""),
    ("mcp nope", 2, ""),
])
def test_commands(capsys, args, code, want):
    assert cli.main(args.split()) == code
    assert want in capsys.readouterr().out


def test_mcp():
    lines = [json.dumps(m).encode() + b"\n" for m in (
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
        {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "hello", "arguments": {"name": "Ada"}}},
    )]
    out = io.BytesIO()
    SERVER.serve(lines, out)
    init, listing, call = [json.loads(line) for line in out.getvalue().splitlines()]
    assert init["result"]["instructions"].startswith("mcptemplate ")
    assert sorted(t["name"] for t in listing["result"]["tools"]) == ["doctor", "hello", "help"]
    assert call["result"]["content"][0]["text"] == "hello, Ada\n"
