# mcpkit

Shared setup commands for local stdio MCP servers (desk, WebBridge and VBA): every tool gets the same `mcp add`, `mcp remove`, `doctor` and `setup`, backed by one catalog of MCP clients, plus the agent guide format, a small MCP server (Go, Python) and [templates](template/README.md) for new tools. Independent project, maintained by superkeyor. The client catalog is derived from the Apache-2.0 [neon-solutions/add-mcp](https://github.com/neon-solutions/add-mcp) registry and CLI (see THIRD-PARTY.txt).

## Commands every tool gets

| Command | What it does |
|---|---|
| `TOOL mcp add [CLIENT ...] [--all \| --list \| --print] [--offline]` | Register the server in detected apps, or print the entry for manual setup |
| `TOOL mcp remove [CLIENT ...] [--all] [--dry-run] [--offline]` | Remove only this server's entry; a second run changes nothing |
| `TOOL doctor [--json]` | Read-only checks with the next step for each problem; no network |
| `TOOL setup [CLIENT ...] [--dry-run] [-y] [--json] [--no-mcp] [--offline]` | doctor's checks, a fix offered for each failure, a recheck and a summary |

Exit status: 0 ok, 1 failure (doctor: a check fails; setup: a fix failed), 2 usage, 3 setup still needs the user. Reports go to stdout, progress and questions to stderr. The help texts of doctor and setup live in `python/mcpkit/usage/` and serve both languages.

## Starting a tool

`template/new.sh LANG NAME [DEST]` makes a new tool from the Go, Python or Rust template; [template/README.md](template/README.md) lists what every tool has.

Every tool hands its arguments to `handle` first: it runs `doctor`, `setup`, `mcp add`, `mcp remove` and their help (`help doctor` is `doctor --help`) and reports any other arguments as not its own. The `guide` package (Go, Python, Rust) reads the agent guide: a preamble whose first paragraph is the MCP instructions, then `## slug: Title` sections that start with a `Read when:` line, `start` first; `Text("")` is the preamble, an index and the start section, `Text("a,b")` those sections. The `server` package (Go, Python) answers MCP's initialize, ping, tools/list and tools/call over stdio, or one message at a time for another transport.

## Go tools

```go
import (
    "github.com/superkeyor/mcpkit"
    "github.com/superkeyor/mcpkit/register"
    "github.com/superkeyor/mcpkit/setup"
)

register.Run(ctx, "peek", exe, []string{"mcp"}, args, mcpkit.Catalog, os.Stdin, os.Stdout, os.Stderr) // mcp add
register.Remove(ctx, "peek", args, mcpkit.Catalog, os.Stdin, os.Stdout, os.Stderr)                    // mcp remove

tool := setup.Tool{Name: "peek", Command: exe, Launch: []string{"mcp"}, Checks: checks} // Catalog nil: mcpkit.Catalog
if code, ok := tool.Handle(ctx, args, os.Stdin, os.Stdout, os.Stderr); ok { os.Exit(code) } // doctor, setup, mcp add/remove
os.Exit(tool.Setup(ctx, args, os.Stdin, os.Stdout, os.Stderr)) // or tool.Doctor(ctx, args, os.Stdout, os.Stderr)
report := tool.Report(ctx, os.Stderr)                          // doctor's report, for an MCP doctor tool
```

Each `setup.Check` has a status (`ok`, `warn`, `fail`, `info`), a detail, a hint (the user's next step), optional `Data` for scripts, and optionally a `Fix` that setup offers to run. setup adds the MCP registration check, asks before each fix (`--yes` skips the questions), checks again, and never replaces an existing entry that launches something else. `register.Lookup` and `register.Registered` read client configs without changing them. `mcpkit.Catalog` is `clients.json` at the imported module version.

## Rust tools

The `mcpkit` crate in `rust/` is the same API. Depend on it by Git tag (`mcpkit = { git = "https://github.com/superkeyor/mcpkit", tag = "vX.Y.Z" }`); it reads `clients.json` and the help texts from this repository, so there is nothing to vendor.

```rust
use mcpkit::{register, setup::{Tool, Check, OK}};

register::run("desk", &exe, &launch, &args, mcpkit::CATALOG, &mut stdin.lock(), &mut stdout, &mut stderr)?; // mcp add
register::remove("desk", &args, mcpkit::CATALOG, &mut stdin.lock(), &mut stdout, &mut stderr)?;          // mcp remove

let mut tool = Tool::new("desk", &exe, &["mcp"]);
tool.checks = Some(Arc::new(|| vec![Check::new("backend", OK, "found")]));
if let Some(code) = tool.handle(&args, None, &mut stdout, &mut stderr) { std::process::exit(code) } // None: stdin, locked only when needed
std::process::exit(tool.setup(&args, &mut stdin.lock(), &mut stdout, &mut stderr)); // or tool.doctor(&args, ...)
let report = tool.report(&mut stderr);                                                // for an MCP doctor tool
```

YAML configs (Hermes) are edited as text and the result is checked by parsing it again; a layout the edit cannot handle is refused with a pointer to `--print`. `rust/examples/register.rs` is the Rust `mcp add` adapter for `scripts/smoke.py`.

## Python tools

Vendor the package with `scripts/vendor.py DEST` (for example `vba/_mcpkit`): it copies the modules, the help texts, `clients.json` and `THIRD-PARTY.txt`, writes `UPSTREAM` with the source commit, and a second run changes nothing. The vendored code imports only relative to itself.

```python
from ._mcpkit.cli import add, remove                   # mcp add / mcp remove: add(server, launch, args, bundle)
from ._mcpkit.doctor import Tool, Check, Fix, OK, FAIL

tool = Tool("vba", [sys.executable, "-m", "vba.cli", "mcp"], checks, scope_help=("APP", "check only this app"))
code = tool.handle(args)          # doctor, setup, mcp add/remove; None for the tool's own commands
sys.exit(tool.setup(args))        # or tool.doctor(args, scope=["word"]); tool.report(scope) for an MCP doctor tool
```

`checks(scope)` returns the tool's own checks; `scope` is whatever the tool parsed itself, such as vba's APP. `launch.launcher(package)` is the launch command for `mcp add`: `uvx -q PACKAGE@latest` when run by uvx, else the current interpreter.

## The catalog

CI probes a pinned npm version of add-mcp on macOS, Windows and Linux with temporary homes. Reviewed client detection signals live in reviewed.json. Entries with a review field require manual setup. clients.json is the current catalog; latest.json identifies an immutable snapshots/<sha256>.json, which running tools fetch (checksum verified) to learn about new clients before falling back to their cached or bundled copy. Scheduled checks run weekly and may also be triggered from Actions. Passing updates publish automatically. Unsupported mappings remain manual. A failed catalog workflow opens one unassigned `catalog-error` issue; an existing open issue suppresses duplicates.

The writers handle JSON/JSONC, TOML and YAML and keep comments and other entries. The fixtures test config file behavior, not end-to-end registration in an installed GUI. User data and machine paths do not belong in this repo. The GitHub Copilot target covers the native VS Code harness and the CLI; it uses `$COPILOT_HOME/mcp-config.json` or `~/.copilot/mcp-config.json`. Setup lists only clients a writer supports on the current platform; unverified upstream entries stay in the catalog for diagnostics and manual setup.

`cmd/register` is a standalone `mcp add` adapter (`register CATALOG SERVER COMMAND [ARG ...] -- [OPTIONS]`) that CI uses to smoke-test the Go writer.

## Development

`scripts/check.sh` runs the local checks; `./build.sh` tests, commits, tags and pushes (try `./build.sh -n`). The tag is the release: Go tools `go get github.com/superkeyor/mcpkit@vX.Y.Z`, Python tools re-run `scripts/vendor.py`.
