#!/usr/bin/env bash
# Local checks before a release: Go format, vet and tests, Python tests, and the adapter smoke test.
# CI (.github/workflows/runtime.yml) runs the same tests on macOS, Linux and Windows.
set -euo pipefail

if [[ "${1-}" == -h || "${1-}" == --help ]]; then
    cat <<'HELP'
check.sh - run mcpkit's local checks.

Usage:
    scripts/check.sh
    -h, --help  show this help

Notes:
    1. Needs go and uv; Python tests run in a throwaway uv environment with tomlkit and ruamel.yaml.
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
echo "check.sh: all checks passed"
