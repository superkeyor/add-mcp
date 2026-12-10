#!/usr/bin/env bash
# Staged release script for mcptemplate (structure: the build.sh template in superkeyor/dockerapp).
set -euo pipefail

# ── Project identity ──────────────────────────────────────────────────────────
REPO_NAME="mcptemplate"
GITHUB_USER="superkeyor"
# --private | --public | --local. Local keeps the git/GitHub code below but skips it at runtime.
REPO_VISIBILITY="${REPO_VISIBILITY---local}"
VERSION_FILE="pyproject.toml"

# ── Switches (true/false; environment overrides; --skip/--only override both) ─
MCPKIT_UPDATE="${MCPKIT_UPDATE-true}" # build: vendor the latest mcpkit release into mcptemplate/_mcpkit first
RUN_BUILD="${RUN_BUILD-true}"         # sdist and wheel into dist/
RUN_COMMIT="${RUN_COMMIT-true}"       # git add -A + commit (after the build succeeded)
RUN_TAG="${RUN_TAG-true}"             # v<version>
RUN_PUSH="${RUN_PUSH-true}"           # push commits and tags to GitHub
RUN_PUBLISH="${RUN_PUBLISH-true}"     # PyPI upload, then run the published version once (irreversible: last)
# No test stage: tests run each time the code changes (AGENTS.md). No sign, deploy or release stage.
# ──────────────────────────────────────────────────────────────────────────────

STAGES=(build commit tag push publish)
REPO_URL="git@github.com:$GITHUB_USER/$REPO_NAME.git"
export PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
export PATH="$PATH:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin"

usage() {
    cat <<'HELP'
build.sh - build mcptemplate, commit, tag, push to GitHub and publish it to PyPI.

Usage:
    bash build.sh [options]
    --only STAGE      run just this stage (repeatable)
    --skip STAGE      skip this stage (repeatable)
    --version X.Y.Z   release this version instead of the next one
    --bump PART       major, minor or patch instead of the automatic rule
    -m, --message M   commit message (default: the version)
    -n, --dry-run     print what each stage would do; change nothing
    -h, --help        show this help

Notes:
    1. Stages run in this order: build, commit, tag, push, publish. All are on by default (switches at the top of the script), so a plain run is a real release: try -n first.
    2. The version is decided before any stage: --version, else the version in pyproject.toml bumped by one patch (patch 9 rolls to the next minor: 0.1.9 -> 0.2.0; minor 9 and patch 9 to the next major). A version ahead of the latest tag is reused, and nothing is bumped when HEAD is tagged and clean (then --only publish finishes an interrupted release).
    3. build writes the version into pyproject.toml and builds a fresh sdist and universal wheel into dist/. It runs no tests: they run each time the code changes (see AGENTS.md).
    4. publish uploads with UV_PUBLISH_TOKEN, otherwise the ~/.pypirc [pypi] token; files already on PyPI are skipped. The credentials are checked before anything changes. An uploaded version cannot be rolled back.
    5. Before pushing or publishing, requires main to contain origin/main. REPO_VISIBILITY=--private or --public creates the GitHub repo on the first push; --local skips push (PyPI still publishes).
    6. Every stage skips work that is already done, so a failed run can simply be repeated.
    7. build first vendors the latest mcpkit release (doctor, setup, mcp add/remove; its newest tag on GitHub) into
       mcptemplate/_mcpkit with that release's scripts/vendor.py, which records the tag's commit in mcptemplate/_mcpkit/UPSTREAM and
       changes nothing when it is current. MCPKIT_UPDATE=false keeps the vendored copy (offline, or an unreleased mcpkit).

Example:
    bash build.sh -n
    bash build.sh --skip publish -m "Fix apply"
HELP
}

# ── Args ──────────────────────────────────────────────────────────────────────
MSG="" DRY=0 ONLY=() SKIP=() BUMP=auto
while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help) usage; exit 0 ;;
        -n|--dry-run) DRY=1; shift ;;
        -m|--message) MSG="${2:?-m needs a message}"; shift 2 ;;
        --only) ONLY+=("${2:?--only needs a stage}"); shift 2 ;;
        --skip) SKIP+=("${2:?--skip needs a stage}"); shift 2 ;;
        --version) VERSION="${2:?--version needs X.Y.Z}"; shift 2 ;;
        --bump) BUMP="${2:?--bump needs major, minor or patch}"; shift 2 ;;
        *) echo "build.sh: unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done
case "$BUMP" in auto|major|minor|patch) ;; *) echo "build.sh: --bump must be major, minor or patch" >&2; exit 2 ;; esac
case "$REPO_VISIBILITY" in --private|--public|--local) ;; *) echo "build.sh: REPO_VISIBILITY must be --private, --public or --local" >&2; exit 2 ;; esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$root"

# ── Runner ────────────────────────────────────────────────────────────────────
in_list() { local x="$1"; shift; local i; for i in "$@"; do [[ "$i" == "$x" ]] && return 0; done; return 1; }

enabled() {
    local stage="$1" var
    var="RUN_$(printf '%s' "$1" | tr '[:lower:]' '[:upper:]')"
    if [[ ${#ONLY[@]} -gt 0 ]]; then in_list "$stage" "${ONLY[@]}"; return; fi
    if [[ ${#SKIP[@]} -gt 0 ]] && in_list "$stage" "${SKIP[@]}"; then return 1; fi
    [[ "${!var-false}" == true ]]
}

# Run a command, or only print it in a dry run.
run() {
    if [[ $DRY == 1 ]]; then
        if [[ "$1" == gh_ ]]; then shift; set -- gh "$@"; fi
        printf '   would run: %s\n' "$*"
    else "$@"; fi
}

gh_() { ep run github -- gh "$@"; }
local_mode() { [[ "$REPO_VISIBILITY" == --local ]]; }
publish_py() { uv run --no-project --python '>=3.11' scripts/publish.py "$@"; }

# ── Version ───────────────────────────────────────────────────────────────────
# Single-digit minor and patch: x.y.9 -> x.(y+1).0 and x.9.9 -> (x+1).0.0.
next_version() {
    local major minor patch
    IFS=. read -r major minor patch <<<"$1"
    case "$BUMP" in
        major) echo "$((major + 1)).0.0" ;;
        minor) echo "$major.$((minor + 1)).0" ;;
        patch) echo "$major.$minor.$((patch + 1))" ;;
        *)
            if ((patch < 9)); then echo "$major.$minor.$((patch + 1))"
            elif ((minor < 9)); then echo "$major.$((minor + 1)).0"
            else echo "$((major + 1)).0.0"; fi ;;
    esac
}

read_file_version() { sed -n 's/^version = "\(.*\)"$/\1/p' "$VERSION_FILE" | head -n 1; }
write_file_version() { sed -i.bak "s/^version = \".*\"$/version = \"$1\"/" "$VERSION_FILE" && rm -f "$VERSION_FILE.bak"; }

resolve_version() {
    local tag file
    tag="$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)"
    tag="${tag#v}"
    file="$(read_file_version)"
    if [[ -n "${VERSION:-}" ]]; then
        :
    elif [[ -n "$tag" && -z "$(git status --porcelain)" ]] && git describe --exact-match --tags --match 'v[0-9]*' HEAD >/dev/null 2>&1; then
        VERSION="$tag"   # already released and nothing changed since
    elif [[ -n "$file" && "$file" != "$tag" ]]; then
        VERSION="$file"  # unreleased version already in the file (first release, or an earlier run that stopped)
    elif [[ -n "$file" ]]; then
        VERSION="$(next_version "$file")"
    else
        echo "build.sh: no version in $VERSION_FILE" >&2; exit 2
    fi
    [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "build.sh: bad version: $VERSION" >&2; exit 2; }
}

# The version file must carry the version that is built and committed.
stamp_version() {
    [[ "$(read_file_version)" != "$VERSION" ]] || return 0
    run write_file_version "$VERSION"
}

# ── Preflight ─────────────────────────────────────────────────────────────────
preflight() {
    if enabled publish; then
        command -v uv >/dev/null || { echo "build.sh: uv not found" >&2; exit 1; }
        publish_py --check
    fi
    if enabled push || enabled publish; then
        [[ "$(git branch --show-current)" == main ]] || { echo "build.sh: not on main" >&2; exit 1; }
        # The repo may not exist yet (the push stage creates it): then there is nothing to compare.
        if git fetch --quiet "$REPO_URL" main 2>/dev/null; then
            git merge-base --is-ancestor FETCH_HEAD HEAD || { echo "build.sh: origin/main has commits not here; pull first" >&2; exit 1; }
        fi
    fi
}

# Copy the newest mcpkit tag into mcptemplate/_mcpkit with its own vendor.py (a shallow clone, so UPSTREAM names the commit).
vendor_mcpkit() {
    [[ "$MCPKIT_UPDATE" == true ]] || { echo "   mcpkit: kept (MCPKIT_UPDATE=false)"; return 0; }
    local url=https://github.com/superkeyor/mcpkit.git tag tmp
    tag="$(git ls-remote --tags --refs --sort=-v:refname "$url" 'v*' | head -n 1 | sed 's#.*refs/tags/##')"
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "build.sh: no mcpkit release tag found at $url" >&2; exit 1; }
    echo "   mcpkit: $tag"
    [[ $DRY == 1 ]] && { echo "   would vendor mcpkit $tag into mcptemplate/_mcpkit"; return 0; }
    tmp="$(mktemp -d)"
    git -c advice.detachedHead=false clone -q --depth 1 --branch "$tag" "$url" "$tmp/mcpkit"
    python3 "$tmp/mcpkit/scripts/vendor.py" mcptemplate/_mcpkit
    rm -rf -- "${tmp:?}"
}

# ── Stages ────────────────────────────────────────────────────────────────────
step_build() {
    stamp_version
    run rm -rf dist
    run mkdir -p dist
    vendor_mcpkit
    run uv build --out-dir dist
    [[ $DRY == 1 ]] && return 0
    [[ -f "dist/mcptemplate-$VERSION.tar.gz" && -f "dist/mcptemplate-$VERSION-py3-none-any.whl" ]] \
        || { echo "build.sh: uv build did not produce the sdist and universal wheel for $VERSION" >&2; exit 1; }
}

step_commit() {
    if [[ -z "$(git status --porcelain)" ]]; then echo "   nothing to commit"; return 0; fi
    git status --short
    run git add -A
    run git commit -q -m "${MSG:-$VERSION}"
}

step_tag() {
    if git describe --exact-match --tags --match 'v[0-9]*' HEAD >/dev/null 2>&1; then echo "   HEAD already tagged"; return 0; fi
    run git tag "v$VERSION"
}

step_push() {
    local_mode && { echo "   local mode: skipping push (no remote)"; return 0; }
    if ! gh_ repo view "$GITHUB_USER/$REPO_NAME" >/dev/null 2>&1; then
        run gh_ repo create "$GITHUB_USER/$REPO_NAME" "$REPO_VISIBILITY"
    fi
    git remote get-url origin >/dev/null 2>&1 || run git remote add origin "$REPO_URL"
    run git push "$REPO_URL" main --tags
}

step_publish() {
    [[ -f "dist/mcptemplate-$VERSION.tar.gz" || $DRY == 1 ]] || { echo "build.sh: nothing built for $VERSION (run the build stage)" >&2; exit 1; }
    run publish_py "$VERSION"
    [[ $DRY == 1 ]] && return 0
    # PyPI can take a moment to serve a new version.
    local wait
    for wait in 5 10 20 30 0; do
        if uvx --quiet --refresh-package mcptemplate "mcptemplate@$VERSION" --version 2>/dev/null; then echo "Done."; return 0; fi
        sleep "$wait"
    done
    echo "build.sh: mcptemplate $VERSION is uploaded, but PyPI does not serve it yet" >&2
    exit 1
}

# ── Main ──────────────────────────────────────────────────────────────────────
for s in ${ONLY[@]+"${ONLY[@]}"} ${SKIP[@]+"${SKIP[@]}"}; do
    in_list "$s" "${STAGES[@]}" || { echo "build.sh: unknown stage: $s" >&2; exit 2; }
done
resolve_version
preflight
for stage in "${STAGES[@]}"; do
    if enabled "$stage"; then
        printf '== %s (%s)\n' "$stage" "$VERSION"
        "step_$stage"
    else
        printf '== %s (skipped)\n' "$stage"
    fi
done
local_mode || printf '\nVisit https://github.com/%s/%s\n' "$GITHUB_USER" "$REPO_NAME"
