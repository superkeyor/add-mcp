#!/usr/bin/env bash
# Staged build/release script for mcptemplate (structure: the build.sh template in superkeyor/dockerapp).
set -euo pipefail

# ── Project identity ──────────────────────────────────────────────────────────
REPO_NAME="mcptemplate"
GITHUB_USER="superkeyor"
# --private | --public | --local. Local keeps the git/GitHub code below but skips it at runtime;
# to go online later change this line (or run REPO_VISIBILITY=--private ./build.sh once).
REPO_VISIBILITY="${REPO_VISIBILITY---local}"
# Installed macOS binary (keep the path stable: macOS permissions follow it). Empty = skip deploy.
DEPLOY_PATH="${MCPTEMPLATE_DEPLOY-}"
VERSION_FILE=""   # the latest git tag is the only record of the version

# ── Switches (true/false; environment overrides; --skip/--only override both) ─
MCPKIT_UPDATE="${MCPKIT_UPDATE-true}" # before test and build: go get the latest mcpkit release
RUN_TEST="${RUN_TEST-true}"           # scripts/check.sh: gofmt, vet, tests, docs, cross-builds
RUN_BUILD="${RUN_BUILD-true}"         # static binaries into dist/
RUN_DEPLOY="${RUN_DEPLOY-true}"       # copy the macOS arm64 binary to DEPLOY_PATH
RUN_COMMIT="${RUN_COMMIT-true}"       # git add -A + commit (after the build succeeded)
RUN_TAG="${RUN_TAG-true}"             # v<version>
RUN_PUSH="${RUN_PUSH-true}"           # create the GitHub repo if missing, push commits and tags
RUN_RELEASE="${RUN_RELEASE-true}"     # GitHub release with the dist/ files
# mcptemplate has no signing (no Developer ID needed) and no package registry: no sign or publish stage.
# ──────────────────────────────────────────────────────────────────────────────

STAGES=(test build deploy commit tag push release)
TARGETS=(linux/amd64 linux/arm64 windows/amd64 windows/arm64 darwin/arm64)
REPO_URL="git@github.com:$GITHUB_USER/$REPO_NAME.git"

usage() {
    cat <<'HELP'
build.sh - test, build, deploy, commit, tag, push and release mcptemplate.

Usage:
    ./build.sh [options]
    --only STAGE      run just this stage (repeatable)
    --skip STAGE      skip this stage (repeatable)
    --version X.Y.Z   release this version instead of the next one
    --bump PART       major, minor or patch instead of the automatic rule
    -m, --message M   commit message (default: "release <version>")
    -n, --dry-run     print what each stage would do; change nothing
    -h, --help        show this help

Notes:
    1. Stages run in this order: test, build, deploy, commit, tag, push, release. All are on by default (switches at the top of the script), so a plain ./build.sh really commits and tags: try -n first.
    2. The version is decided before any stage: --version, else the latest git tag bumped by one patch (patch 9 rolls to the next minor: 0.1.9 -> 0.2.0; minor 9 and patch 9 to the next major; first release 0.1.0). Nothing is bumped when HEAD is tagged and the tree is clean.
    3. test runs scripts/check.sh. build makes static CGO_ENABLED=0 binaries dist/mcptemplate-<os>-<arch> (.exe on Windows) for linux amd64/arm64, windows amd64/arm64 and darwin arm64, plus dist/SHA256SUMS, stamped with the version.
    4. deploy copies dist/mcptemplate-darwin-arm64 to $MCPTEMPLATE_DEPLOY (empty, the default, skips) on macOS arm64 hosts only, and skips an identical file. A running `mcptemplate mcp` keeps its old binary until its MCP client restarts it.
    5. REPO_VISIBILITY=--local (the default here) skips push and release; --private or --public creates the GitHub repo on the first push.
    6. Every stage skips work that is already done, so a failed run can simply be repeated.
    7. Before test and build, the latest mcpkit release (github.com/superkeyor/mcpkit, its newest tag) is fetched straight from GitHub into go.mod; the commit records it. MCPKIT_UPDATE=false keeps the version in go.mod (offline, or testing an unreleased mcpkit).

Example:
    ./build.sh -n
    ./build.sh --skip commit --skip tag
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

resolve_version() {
    local tag
    tag="$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)"
    tag="${tag#v}"
    if [[ -n "${VERSION:-}" ]]; then
        :
    elif [[ -n "$tag" && -z "$(git status --porcelain)" ]] && git describe --exact-match --tags --match 'v[0-9]*' HEAD >/dev/null 2>&1; then
        VERSION="$tag"   # already released and nothing changed since
    elif [[ -n "$tag" ]]; then
        VERSION="$(next_version "$tag")"
    else
        VERSION="0.1.0"
    fi
    [[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "build.sh: bad version: $VERSION" >&2; exit 2; }
}

# ── Preflight ─────────────────────────────────────────────────────────────────
preflight() {
    local_mode && return 0
    enabled push || enabled release || return 0
    [[ "$(git branch --show-current)" == main ]] || { echo "build.sh: not on main" >&2; exit 1; }
    # The repo may not exist yet (the push stage creates it): then there is nothing to compare.
    if git fetch --quiet "$REPO_URL" main 2>/dev/null; then
        git merge-base --is-ancestor FETCH_HEAD HEAD || { echo "build.sh: $REPO_NAME has commits not here; pull first" >&2; exit 1; }
    fi
}

# ── Stages ────────────────────────────────────────────────────────────────────
step_test() {
    run scripts/check.sh
}

step_build() {
    run rm -rf dist
    run mkdir -p dist
    local target os arch out
    for target in "${TARGETS[@]}"; do
        os="${target%/*}" arch="${target#*/}"
        out="dist/mcptemplate-$os-$arch"
        [[ "$os" == windows ]] && out+=".exe"
        printf '   %s\n' "$target"
        CGO_ENABLED=0 GOOS="$os" GOARCH="$arch" \
            run go build -trimpath -ldflags "-s -w -X main.version=$VERSION" -o "$out" .
    done
    # Portable checksums: sha256sum on Linux, shasum on macOS.
    if [[ $DRY == 1 ]]; then echo "   would write dist/SHA256SUMS"; return 0; fi
    (
        cd dist
        if command -v sha256sum >/dev/null 2>&1; then sha256sum mcptemplate-* >SHA256SUMS; else shasum -a 256 mcptemplate-* >SHA256SUMS; fi
    )
}

step_deploy() {
    [[ -n "$DEPLOY_PATH" ]] || { echo "   deploy disabled (empty MCPTEMPLATE_DEPLOY)"; return 0; }
    [[ "$(uname -s)/$(uname -m)" == Darwin/arm64 ]] || { echo "   not a macOS arm64 host; skipping"; return 0; }
    [[ -f dist/mcptemplate-darwin-arm64 || $DRY == 1 ]] || { echo "   nothing built to deploy (run the build stage)"; return 0; }
    if cmp -s dist/mcptemplate-darwin-arm64 "$DEPLOY_PATH" 2>/dev/null; then echo "   already deployed: $DEPLOY_PATH"; return 0; fi
    run mkdir -p "$(dirname "$DEPLOY_PATH")"
    # Replace rather than overwrite, so a running copy is not corrupted.
    run rm -f "$DEPLOY_PATH"
    run cp dist/mcptemplate-darwin-arm64 "$DEPLOY_PATH"
    run chmod 755 "$DEPLOY_PATH"
    [[ $DRY == 1 ]] || "$DEPLOY_PATH" version
}

step_commit() {
    if [[ -z "$(git status --porcelain)" ]]; then echo "   nothing to commit"; return 0; fi
    git status --short
    run git add -A
    run git commit -q -m "${MSG:-release $VERSION}"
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

step_release() {
    local_mode && { echo "   local mode: skipping release"; return 0; }
    if gh_ release view "v$VERSION" --repo "$GITHUB_USER/$REPO_NAME" >/dev/null 2>&1; then echo "   v$VERSION already released"; return 0; fi
    run gh_ release create "v$VERSION" dist/* --repo "$GITHUB_USER/$REPO_NAME" --generate-notes
}

# Use the newest mcpkit tag, asked of GitHub directly (the module proxy can lag a fresh tag).
update_mcpkit() {
    [[ "$MCPKIT_UPDATE" == true ]] || { echo "== mcpkit (kept: MCPKIT_UPDATE=false)"; return 0; }
    enabled test || enabled build || return 0
    echo "== mcpkit (latest)"
    GOPRIVATE=github.com/superkeyor/mcpkit run go get github.com/superkeyor/mcpkit@latest
    run go mod tidy
}

# ── Main ──────────────────────────────────────────────────────────────────────
for s in ${ONLY[@]+"${ONLY[@]}"} ${SKIP[@]+"${SKIP[@]}"}; do
    in_list "$s" "${STAGES[@]}" || { echo "build.sh: unknown stage: $s" >&2; exit 2; }
done
resolve_version
preflight
update_mcpkit
for stage in "${STAGES[@]}"; do
    if enabled "$stage"; then
        printf '== %s (%s)\n' "$stage" "$VERSION"
        "step_$stage"
    else
        printf '== %s (skipped)\n' "$stage"
    fi
done
local_mode || printf '\nVisit https://github.com/%s/%s\n' "$GITHUB_USER" "$REPO_NAME"
