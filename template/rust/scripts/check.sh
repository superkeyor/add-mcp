#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
    cat <<'HELP'
Check mcptemplate: format, lint and tests.

Usage:
    scripts/check.sh
    -h, --help     Show this help.

Notes:
    1. Runs formatting, lint, and tests with the locked Cargo dependencies.
    2. Exits non-zero at the first failure.

Example:
    scripts/check.sh
HELP
    exit 0
fi
if [[ $# -ne 0 ]]; then
    printf 'Unknown argument. Run %s --help.\n' "$0" >&2
    exit 2
fi

cd "$(dirname "${BASH_SOURCE[0]}")/.."
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
