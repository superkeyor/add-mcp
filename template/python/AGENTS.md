# AGENTS.md

mcptemplate: SUMMARY. A command line and an MCP server (`mcptemplate mcp`) over the same commands; built from mcpkit's Python template.

## Work

- Run the tests and this checkout's command line only as README's Test section shows. After every change to `mcptemplate/`, `tests/` or `pyproject.toml`, run the tests and fix what fails before calling the work done.
- A command lives in `mcptemplate/cli.py`: its code in `run`, its help in `COMMAND_HELP` and a line in `USAGE`. Its MCP tool in `mcptemplate/mcp.py` builds the same arguments and runs `cli.run`; never give the tool its own logic.
- `doctor`, `setup` (alias `install`) and `uninstall` come from the vendored mcpkit (`Tool.handle`); the tool's own (engine) checks and their undo (`removals`) are in `mcptemplate/checks.py`. Never edit `mcptemplate/_mcpkit/`: `build.sh` vendors it from mcpkit's newest release.
- The agent guide is `mcptemplate/guide.md` (mcpkit's guide format; inside the package so it ships in the wheel). Update it when commands or rules change; its first paragraph is the MCP instructions, so keep it short.
- Help texts: one-line description, Usage with aligned flags (`-h, --help` last), numbered Notes, Example.
- Release with `./build.sh` (see `./build.sh --help`): it builds the wheel and publishes it to PyPI.
- Before changing the generated `build.sh`, follow the [mcpkit refresh instructions](https://github.com/superkeyor/mcpkit/blob/main/template/README.md#refreshing-buildsh).
