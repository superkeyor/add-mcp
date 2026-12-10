#!/usr/bin/env bash
# Staged build/release script. Keep the stage names and order; delete stages the project does not need.
set -euo pipefail

# ── Project identity ──────────────────────────────────────────────────────────
REPO_NAME="mcptemplate"
GITHUB_USER="superkeyor"
# --private | --public | --local. Local keeps the git/GitHub code below but skips it at runtime;
# to go online later change this line (or run REPO_VISIBILITY=--private ./build.sh once).
REPO_VISIBILITY="${REPO_VISIBILITY---local}"
DEPLOY_DIR="${MCPTEMPLATE_DEPLOY_DIR-}"
VERSION_FILE="Cargo.toml"

# ── Switches (true/false; environment overrides; --skip/--only override both) ─
RUN_TEST="${RUN_TEST-true}"           # format, lint, tests
RUN_BUILD="${RUN_BUILD-true}"         # artifacts into dist/
RUN_DEPLOY="${RUN_DEPLOY-false}"       # copy the result to its installed location
RUN_COMMIT="${RUN_COMMIT-false}"       # git add -A + commit (after the build succeeded)
RUN_TAG="${RUN_TAG-false}"             # v<version>
RUN_PUSH="${RUN_PUSH-false}"           # create the GitHub repo if missing, push commits and tags
RUN_RELEASE="${RUN_RELEASE-false}"     # GitHub release with dist/ files
# Release targets as OS/ARCH (dist/mcptemplate-OS-ARCH[.exe]); Rust triples and toolchain: rust_triple, rust-toolchain.toml.
TARGETS=(darwin/arm64 linux/amd64 linux/arm64 windows/amd64 windows/arm64)
# ──────────────────────────────────────────────────────────────────────────────

STAGES=(test build deploy commit tag push release)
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
    1. Stages run in order: test, build, deploy, commit, tag, push, release. Test and build run by default.
    2. The version is decided before any stage: --version, else the Cargo.toml or latest tag, bumped by one patch (patch 9 rolls to the next minor: 0.1.9 -> 0.2.0; minor 9 and patch 9 to the next major). A version already ahead of the latest tag is reused, and nothing is bumped when HEAD is tagged and clean.
    3. Build compiles the currently locked Cargo version for every target into dist/mcptemplate-<os>-<arch> (.exe on Windows) plus dist/SHA256SUMS: macOS natively, Linux with cargo-zigbuild (glibc 2.28 or newer), Windows with cargo-xwin (MSVC; Homebrew's llvm). Needs a macOS arm64 host; rust-toolchain.toml pins Rust and the targets. Set the Cargo version and update Cargo.lock before building a different version.
    4. REPO_VISIBILITY=--local skips push and release; --private or --public creates the GitHub repo on the first push.
    5. Deployment needs MCPTEMPLATE_DEPLOY_DIR and refuses to overwrite a different executable.

Example:
    ./build.sh -n
    ./build.sh --only test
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

read_file_version() { sed -n 's/^version = "\(.*\)"$/\1/p' "$VERSION_FILE" | head -n 1; }

resolve_version() {
    local tag file=""
    tag="$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)"
    tag="${tag#v}"
    [[ -z "$VERSION_FILE" ]] || file="$(read_file_version)"
    if [[ -n "${VERSION:-}" ]]; then
        :
    elif [[ -n "$tag" && -z "$(git status --porcelain)" ]] && git describe --exact-match --tags --match 'v[0-9]*' HEAD >/dev/null 2>&1; then
        VERSION="$tag"   # already released and nothing changed since
    elif [[ -n "$file" && "$file" != "$tag" ]]; then
        VERSION="$file"  # unreleased version already in the file (first release, or an earlier run that stopped)
    elif [[ -n "${file:-$tag}" ]]; then
        VERSION="$(next_version "${file:-$tag}")"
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
    [[ -x scripts/check.sh ]] || { echo "   no scripts/check.sh"; return 0; }
    run scripts/check.sh
}

# OS/ARCH -> Rust target triple.
rust_triple() {
    case "$1" in
        darwin/arm64) echo aarch64-apple-darwin ;;
        linux/amd64) echo x86_64-unknown-linux-gnu ;;
        linux/arm64) echo aarch64-unknown-linux-gnu ;;
        windows/amd64) echo x86_64-pc-windows-msvc ;;
        windows/arm64) echo aarch64-pc-windows-msvc ;;
        *) echo "build.sh: unknown target $1" >&2; return 1 ;;
    esac
}

step_build() {
    [[ "$(read_file_version)" == "$VERSION" ]] || {
        printf 'Set the intended version in Cargo.toml and update Cargo.lock first.\n' >&2
        return 1
    }
    [[ "$(uname -s)/$(uname -m)" == Darwin/arm64 ]] || { echo "build.sh: build needs a macOS arm64 host" >&2; return 1; }
    # Homebrew's rustup and llvm are keg-only; llvm (clang-cl, lld-link) only for cargo-xwin.
    local brew_opt=/opt/homebrew/opt
    local PATH="$HOME/.cargo/bin:$brew_opt/rustup/bin:$PATH:$brew_opt/llvm/bin"
    local target os arch triple exe out
    run rm -rf dist
    run mkdir -p dist
    for target in "${TARGETS[@]}"; do
        os="${target%/*}" arch="${target#*/}"
        triple="$(rust_triple "$target")"
        exe="$REPO_NAME" out="dist/$REPO_NAME-$os-$arch"
        [[ "$os" == windows ]] && { exe+=".exe"; out+=".exe"; }
        printf '   %s (%s)\n' "$target" "$triple"
        case "$os" in
            darwin) run cargo build --locked --release --target "$triple" ;;
            linux) run cargo zigbuild --locked --release --target "$triple.2.28" ;;
            windows) run cargo xwin build --locked --release --target "$triple" ;;
        esac
        run cp "target/$triple/release/$exe" "$out"
    done
    # Portable checksums: sha256sum on Linux, shasum on macOS.
    if [[ $DRY == 1 ]]; then echo "   would write dist/SHA256SUMS"; return 0; fi
    (
        cd dist
        if command -v sha256sum >/dev/null 2>&1; then sha256sum "$REPO_NAME"-* >SHA256SUMS; else shasum -a 256 "$REPO_NAME"-* >SHA256SUMS; fi
    )
}

step_deploy() {
    [[ -n "$DEPLOY_DIR" ]] || { echo "   deploy disabled (empty deploy dir)"; return 0; }
    local executable destination installed
    executable="$REPO_NAME"
    destination="$DEPLOY_DIR/$executable"
    local built="dist/$REPO_NAME-darwin-arm64"
    [[ "$(uname -s)/$(uname -m)" == Darwin/arm64 ]] || { echo "   not a macOS arm64 host; skipping"; return 0; }
    [[ -f "$built" ]] || { printf 'Build %s first.\n' "$built" >&2; return 1; }
    if cmp -s "$built" "$destination"; then return 0; fi
    installed="$(command -v "$executable" || true)"
    if [[ -e "$destination" || -L "$destination" || -n "$installed" ]]; then
        printf 'Refusing to overwrite or shadow an existing %s executable.\n' "$executable" >&2
        return 1
    fi
    run cp -n "$built" "$destination"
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
