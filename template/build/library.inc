# @build project
# ── Project identity ──────────────────────────────────────────────────────────
REPO_NAME="mcpkit"
GITHUB_USER="superkeyor"
# --private | --public | --local. Local keeps the git/GitHub code below but skips it at runtime;
# to go online later change this line (or run REPO_VISIBILITY=--private ./build.sh once).
REPO_VISIBILITY="${REPO_VISIBILITY---public}"
VERSION_FILE=""   # the latest git tag is the only record of the version

# ── Switches (true/false; environment overrides; --skip/--only override both) ─
RUN_TEST="${RUN_TEST-true}"           # scripts/check.sh: gofmt, vet, Go and Python tests, adapter smoke test
RUN_COMMIT="${RUN_COMMIT-true}"       # git add -A + commit (after the tests passed)
RUN_TAG="${RUN_TAG-true}"             # v<version>: the Go module version tools import
RUN_PUSH="${RUN_PUSH-true}"           # create the GitHub repo if missing, push commits and tags
# A library: no build, deploy or release stage (the tag is the release), no signing, no package registry.
# ──────────────────────────────────────────────────────────────────────────────

STAGES=(test commit tag push)
REPO_URL="git@github.com:$GITHUB_USER/$REPO_NAME.git"
# @end project

# @build help
usage() {
    cat <<'HELP'
build.sh - test, commit, tag and push mcpkit.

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
    1. Stages run in this order: test, commit, tag, push. All are on by default (switches at the top of the script), so a plain ./build.sh really commits and tags: try -n first.
    2. The version is decided before any stage: --version, else the latest git tag bumped by one patch (patch 9 rolls to the next minor: 0.1.9 -> 0.2.0; minor 9 and patch 9 to the next major; first release 0.1.0). Nothing is bumped when HEAD is tagged and the tree is clean.
    3. test runs scripts/check.sh. The tag is the release: Go tools then run go get github.com/superkeyor/mcpkit@v<version>, and Python tools vendor it with scripts/vendor.py.
    4. REPO_VISIBILITY=--local skips push; --private or --public creates the GitHub repo on the first push.
    5. Every stage skips work that is already done, so a failed run can simply be repeated.

Example:
    ./build.sh -n
    ./build.sh --skip commit --skip tag
HELP
}
# @end help

# @build step_test
step_test() {
    run scripts/check.sh
}
# @end step_test
