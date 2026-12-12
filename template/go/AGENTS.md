# AGENTS.md

mcptemplate: SUMMARY. A command line and an MCP server (`mcptemplate mcp`) over the same commands; built from mcpkit's Go template.

## Work

- Run `scripts/check.sh` (gofmt, vet, tests, cross-builds) after every change and fix what fails before calling the work done.
- A command lives in `cli.go` (its help in `commandHelp`, a line in `usage`) and is dispatched in `run` (`main.go`). Its MCP tool in `mcp.go` builds the same arguments and calls `runTool`; never give the tool its own logic.
- `doctor`, `setup` (alias `install`) and `uninstall` come from mcpkit (`setup.Tool.Handle`); the tool's own (engine) checks and their undo (`Removals`) are in `setup.go`.
- The agent guide is `docs/guide.md` (mcpkit's guide format). Update it when commands or rules change; its first paragraph is the MCP instructions, so keep it short.
- Help texts: one-line description, Usage with aligned flags (`-h, --help` last), numbered Notes, Example.
- Release with `./build.sh` (see `./build.sh --help`); it builds five platforms and first updates mcpkit to its newest release.
- Before changing the generated `build.sh`, follow the [mcpkit refresh instructions](https://github.com/superkeyor/mcpkit/blob/main/template/README.md#refreshing-buildsh).
