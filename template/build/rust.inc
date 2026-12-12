# @build project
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
# @end help

# @build helpers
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
# @end helpers

# @build step_build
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
    # update's release source (src/setup.rs reads it at compile time): this repo's GitHub releases, none in local mode.
    export MCPKIT_RELEASE_SOURCE="$GITHUB_USER/$REPO_NAME"
    local_mode && MCPKIT_RELEASE_SOURCE=""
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
        if [[ $DRY == 0 ]]; then printf '   built %s\n' "$out"; fi
    done
    # Portable checksums: sha256sum on Linux, shasum on macOS.
    if [[ $DRY == 1 ]]; then echo "   would write dist/SHA256SUMS"; return 0; fi
    (
        cd dist
        if command -v sha256sum >/dev/null 2>&1; then sha256sum "$REPO_NAME"-* >SHA256SUMS; else shasum -a 256 "$REPO_NAME"-* >SHA256SUMS; fi
    )
}
# @end step_build

# @build step_deploy
step_deploy() {
    [[ -n "$DEPLOY_DIR" ]] || { echo "   deploy disabled (empty deploy dir)"; return 0; }
    local executable destination installed planned_build=false
    executable="$REPO_NAME"
    destination="$DEPLOY_DIR/$executable"
    local built="dist/$REPO_NAME-darwin-arm64"
    [[ "$(uname -s)/$(uname -m)" == Darwin/arm64 ]] || { echo "   not a macOS arm64 host; skipping"; return 0; }
    if [[ $DRY == 1 ]] && enabled build; then planned_build=true; fi
    [[ -f "$built" || $planned_build == true ]] || { printf 'Build %s first.\n' "$built" >&2; return 1; }
    if [[ $planned_build == false ]] && cmp -s "$built" "$destination"; then
        printf '   already deployed at %s\n' "$destination"
        return 0
    fi
    installed="$(command -v "$executable" || true)"
    if [[ -e "$destination" || -L "$destination" || -n "$installed" ]]; then
        printf 'Refusing to overwrite or shadow an existing %s executable.\n' "$executable" >&2
        return 1
    fi
    if [[ $DRY == 1 ]]; then
        printf '   would deploy %s to %s\n' "$built" "$destination"
        return 0
    fi
    run cp -n "$built" "$destination"
    cmp -s "$built" "$destination" || { printf 'Could not verify deployment at %s.\n' "$destination" >&2; return 1; }
    printf '   deployed %s to %s\n' "$built" "$destination"
}
# @end step_deploy
