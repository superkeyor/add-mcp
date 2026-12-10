"""mcptemplate's MCP server (stdio). Each tool builds a command's arguments and runs it through cli.run, so the
command line and MCP behave the same."""
import json

from . import ToolError, __version__
from ._mcpkit.server import Server, Tool, text
from .checks import tool
from .cli import run
from .guide import GUIDE

READ_ONLY = {"readOnlyHint": True}


def command(args):
    """A command's text as a tool result; a ToolError reads as an error result."""
    try:
        return text(run(args))
    except ToolError as exc:
        return text(str(exc), error=True)


def schema(**properties):
    return {"type": "object", "properties": properties, "additionalProperties": False}


SERVER = Server("mcptemplate", __version__, GUIDE.instructions, (
    Tool("help", "Read the mcptemplate agent guide. Call this first.",
         schema(topic={"type": "string", "description": '"guide [SECTION[,SECTION]]" for the agent guide (default), '
                                                        "or a command name"}),
         lambda a: command(["help", *(a.get("topic", "").split() or ["guide"])]), READ_ONLY),
    Tool("doctor", "Read-only setup checks with the next step for each problem; mcptemplate setup in a terminal "
                   "fixes what it can.",
         schema(), lambda a: text(json.dumps(tool().report(), indent=2)), READ_ONLY),
    Tool("hello", "Greet someone: the template's sample tool.",
         schema(name={"type": "string", "description": "Who to greet (default: world)"}),
         lambda a: command(["hello", *([a["name"]] if a.get("name") else [])]), READ_ONLY),
))
