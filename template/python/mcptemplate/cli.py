"""The command line. The MCP tools run the same commands through run(), so both interfaces behave the same."""
import sys

from . import ToolError, __version__
from ._mcpkit.guide import GuideError

USAGE = """\
mcptemplate - SUMMARY.

Usage:
    mcptemplate COMMAND [ARGS]
    hello [NAME]    greet NAME (default: world)
    doctor          check the setup and print the next step for each problem
    setup           fix what doctor finds and register the MCP server in your apps
    mcp             serve MCP on stdio; mcp add | mcp remove [CLIENT ...] registers it
    help            this help; help COMMAND; help guide [SECTION[,SECTION]]
    version         print the version
    -V, --version   print the version
    -h, --help      show this help

Notes:
    1. help COMMAND is the same as COMMAND --help.
    2. Exit status: 0 ok, 1 failure, 2 usage, 3 setup still needs the user.
    3. The agent guide: mcptemplate help guide.

Example:
    mcptemplate hello Ada
"""

COMMAND_HELP = {
    "hello": """\
Greet someone: the template's sample command.

Usage:
    mcptemplate hello [NAME]
    NAME          who to greet (default: world)
    -h, --help    show this help

Notes:
    1. Prints one line.

Example:
    mcptemplate hello Ada
""",
    "mcp": """\
Run mcptemplate's MCP server on stdio, or register it in apps.

Usage:
    mcptemplate mcp
    mcptemplate mcp add [CLIENT ...] [--all | --list | --print] [--offline]
    mcptemplate mcp remove [CLIENT ...] [--all] [--dry-run] [--offline]
    -h, --help    show this help

Notes:
    1. MCP clients start mcptemplate mcp themselves; mcp add writes that entry into their configs.
    2. mcptemplate help mcp add shows the options of add; likewise remove.

Example:
    mcptemplate mcp add --list
""",
}


class UsageError(ToolError):
    """A command used wrongly: exit status 2."""

    def __init__(self, command, message):
        super().__init__(f"mcptemplate {command}: {message}; see mcptemplate {command} --help")


def run(args):
    """Run a command that answers with text; raises ToolError or UsageError."""
    command, rest = args[0], args[1:]
    if command in COMMAND_HELP and ("-h" in rest or "--help" in rest):
        return COMMAND_HELP[command]
    if command == "help":
        if not rest:
            return USAGE
        if rest[0] == "guide":
            try:
                from .guide import GUIDE
                return GUIDE.text("".join(rest[1:]))
            except GuideError as exc:
                raise UsageError("help", str(exc)) from None
        if len(rest) == 1 and rest[0] in COMMAND_HELP:
            return COMMAND_HELP[rest[0]]
        raise UsageError("help", f"unknown command {' '.join(rest)!r}")
    if command == "hello":
        if not rest:
            return "hello, world\n"
        if len(rest) == 1 and not rest[0].startswith("-"):
            return f"hello, {rest[0]}\n"
        raise UsageError("hello", "give at most one NAME")
    raise ToolError(f"mcptemplate: unknown command {command!r}; see mcptemplate --help")


def main(argv=None):
    argv = sys.argv[1:] if argv is None else list(argv)
    if not argv or argv[0] in ("-h", "--help"):
        print(USAGE, end="")
        return 0
    if argv[0] in ("-V", "--version", "version"):
        print(f"mcptemplate {__version__}")
        return 0
    # doctor, setup, mcp add, mcp remove and their help come from mcpkit.
    from .checks import tool
    code = tool().handle(argv)
    if code is not None:
        return code
    if argv[0] == "mcp" and len(argv) == 1:
        from .mcp import SERVER
        return SERVER.serve()
    if argv[0] == "mcp" and not {"-h", "--help"} & set(argv[1:]):
        print(UsageError("mcp", f"unknown argument {argv[1]!r}"), file=sys.stderr)
        return 2
    try:
        print(run(argv), end="")
        return 0
    except UsageError as exc:
        print(exc, file=sys.stderr)
        return 2
    except ToolError as exc:
        print(exc, file=sys.stderr)
        return 2 if "unknown command" in str(exc) else 1


if __name__ == "__main__":
    sys.exit(main())
