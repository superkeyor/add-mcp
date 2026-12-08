# add-mcp client catalog

Global stdio client registrations for Peek, WebBridge and VBA. The catalog is derived from the Apache-2.0 [neon-solutions/add-mcp](https://github.com/neon-solutions/add-mcp) registry and CLI. Independent project, maintained by superkeyor.

CI probes a pinned npm version on macOS, Windows and Linux with temporary homes. Reviewed client detection signals live in reviewed.json. Entries with a review field require manual setup. clients.json is the current catalog; latest.json identifies an immutable snapshots/<sha256>.json for release bundling. Fetch the manifest first and verify the snapshot checksum before use. Scheduled checks run weekly and may also be triggered from Actions.

The fixtures test config file behavior, not end-to-end registration in an installed GUI. User data and machine paths do not belong in this repo.

The Go register package implements the shared guided installer. Go consumers compile it directly. Python consumers can bundle the cmd/register adapter, which takes the catalog, server name, executable and launch arguments before a literal --. A release runs scripts/refresh-catalog.py once to write clients.json and clients.lock.json into its package. Runtime discovery downloads only declarative data. The reviewed local writers handle JSON/JSONC, TOML and YAML.

Passing updates publish automatically. Unsupported mappings remain manual. A failed catalog workflow opens one unassigned `catalog-error` issue; an existing open issue suppresses duplicates.

## Reuse the writers

Go projects import `github.com/superkeyor/add-mcp/register`. Python projects can
package `python/` or vendor `python/add_mcp_registration/` from a pinned commit.
The Python entry point is `add_mcp_registration.cli.add(server, launch, args, bundle)`.
Pass the server name, a list containing its executable and arguments, the
options after `mcp add`, and the path to the bundled `clients.json` snapshot.
Both writers use the same published catalog and can register clients offline.

The GitHub Copilot target covers the native VS Code harness and the CLI. It uses `$COPILOT_HOME/mcp-config.json` or `~/.copilot/mcp-config.json`.

Setup lists only clients a writer supports on the current platform. Unverified upstream entries stay in the generated catalog for diagnostics and explicit manual setup.
