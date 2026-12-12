# mcptemplate

SUMMARY. Use it from a terminal or as an MCP server.

## Install

Download the binary for your platform from the releases, put it on your PATH, then:

```bash
mcptemplate setup        # checks, fixes what it can, and adds the MCP server to your apps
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

## Development

```bash
scripts/check.sh         # gofmt, vet, tests, cross-builds
./build.sh -n            # what a release would do
```

Built with [mcpkit](https://github.com/superkeyor/mcpkit) (shared setup commands, guide format).
