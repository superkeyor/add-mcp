"""The agent guide (guide.md), shared by mcptemplate help guide and the MCP help tool. Its first paragraph is the
MCP server's instructions; mcpkit parses it."""
from pathlib import Path

from ._mcpkit import guide

GUIDE = guide.parse(Path(__file__).with_name("guide.md").read_text(encoding="utf-8"))
