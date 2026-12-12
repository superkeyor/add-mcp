# @build project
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
# @end project

# @build help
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
    5. REPO_VISIBILITY=--local skips push and release; --private or --public creates the GitHub repo on the first push.
    6. Every stage skips work that is already done, so a failed run can simply be repeated.
    7. Before test and build, the latest mcpkit release (github.com/superkeyor/mcpkit, its newest tag) is fetched straight from GitHub into go.mod; the commit records it. MCPKIT_UPDATE=false keeps the version in go.mod (offline, or testing an unreleased mcpkit).

Example:
    ./build.sh -n
    ./build.sh --skip commit --skip tag
HELP
}
# @end help

# @build helpers
# Use the newest mcpkit tag, asked of GitHub directly (the module proxy can lag a fresh tag).
update_mcpkit() {
    [[ "$MCPKIT_UPDATE" == true ]] || { echo "== mcpkit (kept: MCPKIT_UPDATE=false)"; return 0; }
    enabled test || enabled build || return 0
    echo "== mcpkit (latest)"
    GOPRIVATE=github.com/superkeyor/mcpkit run go get github.com/superkeyor/mcpkit@latest
    run go mod tidy
}
# @end helpers

# @build prepare
update_mcpkit
# @end prepare

# @build step_test
step_test() {
    run scripts/check.sh
}
# @end step_test

# @build step_build
step_build() {
    run rm -rf dist
    run mkdir -p dist
    # update's release source: this repo's GitHub releases, none in local mode.
    local source="$GITHUB_USER/$REPO_NAME"
    local_mode && source=""
    local target os arch out
    for target in "${TARGETS[@]}"; do
        os="${target%/*}" arch="${target#*/}"
        out="dist/mcptemplate-$os-$arch"
        [[ "$os" == windows ]] && out+=".exe"
        CGO_ENABLED=0 GOOS="$os" GOARCH="$arch" \
            run go build -trimpath -ldflags "-s -w -X main.version=$VERSION -X main.releaseSource=$source" -o "$out" .
        if [[ $DRY == 0 ]]; then printf '   built %s\n' "$out"; fi
    done
    # Portable checksums: sha256sum on Linux, shasum on macOS.
    if [[ $DRY == 1 ]]; then echo "   would write dist/SHA256SUMS"; return 0; fi
    (
        cd dist
        if command -v sha256sum >/dev/null 2>&1; then sha256sum mcptemplate-* >SHA256SUMS; else shasum -a 256 mcptemplate-* >SHA256SUMS; fi
    )
}
# @end step_build

# @build step_deploy
step_deploy() {
    [[ -n "$DEPLOY_PATH" ]] || { echo "   deploy disabled (empty MCPTEMPLATE_DEPLOY)"; return 0; }
    [[ "$(uname -s)/$(uname -m)" == Darwin/arm64 ]] || { echo "   not a macOS arm64 host; skipping"; return 0; }
    local built="dist/mcptemplate-darwin-arm64" destination="$DEPLOY_PATH" installed_version
    local planned_build=false
    if [[ $DRY == 1 ]] && enabled build; then planned_build=true; fi
    [[ -f "$built" || $planned_build == true ]] || { echo "   nothing built to deploy (run the build stage)"; return 0; }
    if [[ $planned_build == false ]] && cmp -s "$built" "$destination"; then
        printf '   already deployed at %s\n' "$destination"
        return 0
    fi
    if [[ $DRY == 1 ]]; then
        printf '   would deploy %s to %s\n' "$built" "$destination"
        return 0
    fi
    run mkdir -p "$(dirname "$destination")"
    # Replace rather than overwrite, so a running copy is not corrupted.
    run rm -f "$destination"
    run cp "$built" "$destination"
    run chmod 755 "$destination"
    installed_version="$("$destination" version)"
    printf '   deployed %s to %s\n' "$installed_version" "$destination"
}
# @end step_deploy
