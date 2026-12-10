#!/usr/bin/env bash
# Single local check for mcptemplate: format, vet, tests, cross-builds.
set -euo pipefail

usage() {
    cat <<'HELP'
check.sh - run mcptemplate's local checks before a commit that touches Go code.

Usage:
    scripts/check.sh [options]
    -h, --help  show this help

Notes:
    1. Runs gofmt -l, go vet ./..., go test ./... and CGO_ENABLED=0 builds for darwin, windows and linux (amd64 and arm64).
    2. Runs govulncheck ./... when it is installed; otherwise prints a note (never installs it).

Example:
    scripts/check.sh
HELP
}

case "${1:-}" in
    -h|--help) usage; exit 0 ;;
    "") ;;
    *) echo "check.sh: unknown argument: $1" >&2; usage >&2; exit 2 ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

step() { printf '== %s\n' "$*"; }

step "gofmt"
unformatted="$(gofmt -l .)"
if [[ -n "$unformatted" ]]; then
    printf 'not gofmt-formatted:\n%s\n' "$unformatted" >&2
    exit 1
fi

step "go vet"
for os in darwin windows linux; do
    GOOS="$os" go vet ./...
done

step "go test"
go test ./...

step "build"
for os in darwin windows linux; do
    for arch in amd64 arm64; do
        CGO_ENABLED=0 GOOS="$os" GOARCH="$arch" go build -o /dev/null ./...
    done
done

if command -v govulncheck >/dev/null 2>&1; then
    step "govulncheck"
    govulncheck ./...
else
    echo "note: govulncheck not installed; skipped"
fi

echo "all checks passed"
