# AGENTS.md

Use the [template guide](template/README.md) when creating MCP projects or changing their scaffolds. For changes to the generated root `build.sh`, follow [Refreshing build.sh](template/README.md#refreshing-buildsh).

Release order: a tool builds against mcpkit's newest *tag* (Go `go get @latest`, Rust's `tag =`, Python's build vendors the newest tag), not this checkout. After changing mcpkit's API, release it (`./build.sh`) before building or publishing a tool that uses the change; until then, test the tool against the checkout (Go: a `go.work` outside the repo naming both folders, `GOWORK=...`; Rust: `cargo test --config 'patch."https://github.com/superkeyor/mcpkit".mcpkit.path="../mcpkit/rust"'`; Python: `scripts/vendor.py DEST`). vba 0.2.6 went to PyPI with the old vendored copy because of this.

Testing `update` live: build a tool twice with `MCPKIT_RELEASE_SOURCE=OWNER/TEST-REPO` (an old and a newer version), publish the newer one's `NAME-<os>-<arch>` files as the latest release of a temporary private repo, run `update --dry-run` (exit 3), `update -y` and `update --dry-run` again (up to date) on each OS with `testkit`, passing `GITHUB_TOKEN` over stdin (`testkit run MACHINE --plain -`) and a throwaway HOME, then delete the repo.
