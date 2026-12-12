# AGENTS.md

mcptemplate: SUMMARY. A command line and an MCP server (`mcptemplate mcp`) over the same commands; built from mcpkit's Rust template.

## Work

- Run `scripts/check.sh` (format, lint, tests) after every change and fix what fails before calling the work done.
- A command lives in `src/cli.rs`: its code, its help text in `COMMAND_HELP` and a line in `USAGE`. Its MCP tool in `src/mcp.rs` builds the same arguments and runs `cli::run`; never give the tool its own logic.
- `doctor`, `setup` (alias `install`) and `uninstall` come from mcpkit (`Tool::handle`); the tool's own (engine) checks and their undo (`removals`) are in `src/setup.rs`.
- The agent guide is `docs/guide.md` (mcpkit's guide format). Update it when commands or rules change; its first paragraph is the MCP instructions, so keep it short.
- Help texts: one-line description, Usage with aligned flags (`-h, --help` last), numbered Notes, Example.
- Release with `./build.sh` (see `./build.sh --help`); it builds five platforms on a macOS arm64 host.
- Before changing the generated `build.sh`, follow the [mcpkit refresh instructions](https://github.com/superkeyor/mcpkit/blob/main/template/README.md#refreshing-buildsh).
