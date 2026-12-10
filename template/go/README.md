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
| `setup` | Fix what doctor finds and register the MCP server |
| `mcp` | Serve MCP on stdio; `mcp add` and `mcp remove` register it in apps |

## Development

```bash
scripts/check.sh         # gofmt, vet, tests, cross-builds
./build.sh -n            # what a release would do
```

Built with [mcpkit](https://github.com/superkeyor/mcpkit) (shared setup commands, guide format).
