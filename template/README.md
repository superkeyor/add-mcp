# Templates

Starting points for local stdio MCP tools in Go, Python and Rust. `new.sh` copies one and names it:

```bash
template/new.sh rust notes ~/Dropbox/Apps/AI/mcp/notes     # see template/new.sh --help
```

For an existing project, keep using its checked-in build script. desk (Rust), wbs (Go) and vba (Python) share template conventions and have project-specific release behavior. To adopt a generated script, render it to a temporary file and compare it with the project script before replacing anything. `scripts/check.sh` builds and tests a project made from each template.

## What every tool has

| Part | Where | What |
|---|---|---|
| Commands | `cli` | `help [COMMAND \| guide [SECTION[,SECTION]]]`, `version` (`-V`, `--version`), `doctor`, `setup [engine \| mcp]` (alias `install`), `uninstall [engine \| mcp]`, `update`, `mcp`, and `-h`/`--help` on each; `help X` is `X --help` |
| Shared commands | mcpkit | `doctor`, `setup`, `install`, `uninstall`, `update` and their help: one call to mcpkit's `handle` |
| MCP server | `mcp` | `help` (topic) and `doctor` (read-only report) tools, plus one tool per command that runs the command's code; instructions are the guide's first paragraph |
| Doctor checks | `setup` (Python: `checks.py`) | the tool's own (engine) checks, each with the user's next step and, when the tool can, a fix that `setup` offers; optional removals that `uninstall` offers |
| Agent guide | `docs/guide.md` (Python: `NAME/guide.md`, to ship in the wheel) | preamble, then `## slug: Title` sections with a `Read when:` line; `start` first; read by mcpkit's guide parser |
| Help texts | `cli` | one block per command: one-line description, Usage with aligned flags (`-h, --help` last), numbered Notes, Example |
| Update | mcpkit `update` (Go, Rust); Python: `uv tool upgrade` | `TOOL update` installs the newest GitHub release: `build.sh` embeds `GITHUB_USER/REPO_NAME` as the release source unless the repo is `--local`, and the release stage uploads `dist/NAME-<os>-<arch>[.exe]` plus `dist/SHA256SUMS`, the names update looks for |
| Build and release | `build.sh` | the dockerapp build.sh template: stages test, build, deploy, commit, tag, push, release (Python: build and publish) |
| Checks | `scripts/check.sh` (Python: the README's Test commands) | format, lint and tests |
| Docs | `AGENTS.md`, `README.md` | agent rules; user and contributor docs |

Exit status everywhere: 0 ok, 1 failure, 2 usage, 3 setup still needs the user.

## Per language

| | Go | Python | Rust |
|---|---|---|---|
| MCP server | mcpkit `server` | mcpkit `server` (vendored) | rmcp |
| mcpkit | Go module at a tag | vendored by `scripts/vendor.py` | crate from Git at a tag |
| Release | binaries for five platforms | PyPI, run with `uvx` | binaries for five platforms |

## Refreshing build.sh

`new.sh` renders a standalone executable from the public `superkeyor/dockerapp` build.sh on main and the matching `template/build/*.inc` file. Edit the shared runner in dockerapp. Edit project settings, help and language-specific stages in the mcpkit profile. Each named block replaces the corresponding default. The profile's `STAGES` array selects the stage functions to include.

From the mcpkit checkout, regenerate the library script or refresh a generated tool explicitly:

```bash
scripts/render-build.py library mcpkit build.sh
scripts/render-build.py rust notes ../notes/build.sh
```

Refresh replaces the specified file. Put custom build changes in the profile before refreshing and review the generated diff before committing. Pass `--template PATH` to render against a local dockerapp checkout.

Refresh preserves the existing script's recognized `REPO_VISIBILITY` default. To set it explicitly, pass `--repo-visibility local|private|public` to the renderer or to `new.sh`. The renderer reports an explicit change and requires the flag if it cannot read the existing default.
