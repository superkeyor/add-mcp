#!/usr/bin/env bash
# Make a project from each template with this checkout's mcpkit and run its checks.
set -euo pipefail

if [[ "${1-}" == -h || "${1-}" == --help ]]; then
    cat <<'HELP'
templates.sh - make a project from each template and run its checks.

Usage:
    scripts/templates.sh [LANG ...]
    LANG        go, python or rust (default: all three)
    -h, --help  show this help

Notes:
    1. Each project is made by template/new.sh in a temporary folder and uses this checkout's mcpkit
       (Go: a replace directive; Rust: a path dependency; Python: vendored), so unreleased changes are tested.
    2. Go runs scripts/check.sh; Rust runs format, lint and tests; Python runs pytest. Needs go, cargo and uv.
    3. Exits non-zero at the first failure.

Example:
    scripts/templates.sh rust
HELP
    exit 0
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
langs=("$@")
[[ ${#langs[@]} -gt 0 ]] || langs=(go python rust)

for lang in "${langs[@]}"; do
    echo "== template $lang"
    dest="$tmp/$lang/demo"
    case "$lang" in
        go)
            # go mod tidy needs the replace first: let new.sh's own attempt fail quietly.
            "$root/template/new.sh" go demo "$dest" --mcpkit v0.0.0 2>/dev/null
            (cd "$dest" && go mod edit -replace "github.com/superkeyor/mcpkit=$root" && go mod tidy && scripts/check.sh)
            ;;
        rust)
            "$root/template/new.sh" rust demo "$dest" --mcpkit v0.0.0
            perl -pi -e 's#^mcpkit = .*#mcpkit = { path = "'"$root"'/rust" }#' "$dest/Cargo.toml"
            (cd "$dest" && cargo fmt --check && cargo clippy -q --all-targets -- -D warnings && cargo test -q)
            ;;
        python)
            "$root/template/new.sh" python demo "$dest" --mcpkit v0.0.0 --repo-visibility private
            "$root/scripts/render-build.py" python demo "$dest/build.sh"
            grep -Fx 'REPO_VISIBILITY="${REPO_VISIBILITY---private}"' "$dest/build.sh" >/dev/null
            (cd "$dest" && PYTHONDONTWRITEBYTECODE=1 uv run -q --no-project --with-editable . --with pytest \
                pytest -p no:cacheprovider -q)
            ;;
        *) echo "templates.sh: unknown LANG $lang" >&2; exit 2 ;;
    esac
    "$dest/build.sh" --help >/dev/null
    REPO_VISIBILITY=--local MCPKIT_UPDATE=false "$dest/build.sh" --only tag --version 1.2.3 -n \
        | grep -F 'would run: git tag v1.2.3' >/dev/null
done
echo "templates.sh: all templates passed"
