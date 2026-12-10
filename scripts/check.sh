#!/usr/bin/env bash
# Local checks before a release: Go format, vet and tests, Python tests, Rust format, lint and tests,
# the adapter smoke test against the Go and Rust adapters, and a project made from each template.
# CI (.github/workflows/runtime.yml) runs the same tests on macOS, Linux and Windows.
set -euo pipefail

if [[ "${1-}" == -h || "${1-}" == --help ]]; then
    cat <<'HELP'
check.sh - run mcpkit's local checks.

Usage:
    scripts/check.sh
    -h, --help  show this help

Notes:
    1. Needs go, uv and cargo; Python tests run in a throwaway uv environment with tomlkit and ruamel.yaml.
    2. Exits non-zero at the first failing check.

Example:
    scripts/check.sh
HELP
    exit 0
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

unformatted="$(gofmt -l .)"
[[ -z "$unformatted" ]] || { echo "gofmt needed: $unformatted" >&2; exit 1; }
go vet ./...
go test ./...
uv run --isolated --no-project --with 'tomlkit>=0.13,<1' --with 'ruamel.yaml>=0.18.6,<0.20' \
    python -m unittest discover -s python -q
go build -o "$tmp/register-smoke" ./cmd/register
python3 scripts/smoke.py "$tmp/register-smoke"
cargo fmt --manifest-path rust/Cargo.toml --check
cargo clippy --manifest-path rust/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml
cargo build --manifest-path rust/Cargo.toml --example register
python3 scripts/smoke.py rust/target/debug/examples/register
scripts/templates.sh
echo "check.sh: all checks passed"
