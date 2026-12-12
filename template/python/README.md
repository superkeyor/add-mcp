# mcptemplate

SUMMARY. Use it from a terminal or as an MCP server.

## Install

```bash
uvx mcptemplate setup        # checks, fixes what it can, and adds the MCP server to your apps
```

## Commands

`mcptemplate help` lists them; `mcptemplate help COMMAND` shows one. The agent guide: `mcptemplate help guide`.

| Command | What it does |
|---|---|
| `hello [NAME]` | Greet someone (the template's sample) |
| `doctor` | Check the setup and print the next step for each problem |
| `setup [engine \| mcp]` | Set up the engine and register the MCP server in your apps (alias `install`) |
| `uninstall [engine \| mcp]` | Remove the MCP server from your apps and undo setup |
| `update` | Update to the newest release, then set up its engine |
| `mcp` | Serve MCP on stdio |

## Test

From the project folder, without bytecode files (the folder may sync) or uv's build lines:

```bash
# the tests
PYTHONDONTWRITEBYTECODE=1 uv run -q --no-project --with-editable . --with pytest pytest -p no:cacheprovider
# the command line of this checkout, here
PYTHONDONTWRITEBYTECODE=1 uv run -q --no-project --with-editable . mcptemplate --help
```

## Publish

`./build.sh -n` shows what a release would do; `./build.sh` builds and publishes to PyPI.

Built with [mcpkit](https://github.com/superkeyor/mcpkit) (shared setup commands, guide format, MCP server), vendored in `mcptemplate/_mcpkit`.
