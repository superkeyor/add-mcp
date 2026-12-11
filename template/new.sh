#!/usr/bin/env bash
# Start a new MCP tool from one of mcpkit's templates (template/go, template/python, template/rust).
set -euo pipefail

usage() {
    cat <<'HELP'
new.sh - start a new MCP tool from an mcpkit template.

Usage:
    template/new.sh LANG NAME [DEST]
    LANG              go, python or rust
    NAME              the tool's name: lowercase letters and digits, starting with a letter
    DEST              the new project's folder (default: ./NAME); must not exist
    --mcpkit TAG      mcpkit release the project depends on (default: this checkout's newest v* tag)
    --repo-visibility MODE
                      build.sh default: local, private or public (default: local)
    -h, --help        show this help

Notes:
    1. Copies template/LANG, then replaces mcptemplate (and MCPTEMPLATE) with NAME in file names and contents.
    2. Go and Rust projects depend on mcpkit TAG from GitHub (Go: new.sh runs go mod tidy); Python projects get
       it vendored into NAME/_mcpkit from this checkout by scripts/vendor.py.
    3. Needs gofmt (Go) or rustfmt (Rust) to format the renamed code.
    4. Then: replace SUMMARY in the guide, README.md and help; replace the sample hello command; read AGENTS.md.
    5. template/README.md lists what every tool built from a template has.
    6. Needs Python 3 and curl: build.sh and .gitignore come from the dockerapp template (superkeyor/dockerapp);
       a template's own .gitignore holds only the lines dockerapp's lacks, appended after it.

Example:
    template/new.sh rust notes ~/Dropbox/Apps/AI/mcp/notes
HELP
}

tag="" pos=() build_args=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help) usage; exit 0 ;;
        --mcpkit) tag="${2:?--mcpkit needs a tag}"; shift 2 ;;
        --repo-visibility) build_args=(--repo-visibility "${2:?--repo-visibility needs a mode}"); shift 2 ;;
        -*) echo "new.sh: unknown option $1" >&2; exit 2 ;;
        *) pos+=("$1"); shift ;;
    esac
done
[[ ${#pos[@]} -ge 2 && ${#pos[@]} -le 3 ]] || { usage >&2; exit 2; }
lang="${pos[0]}" name="${pos[1]}" dest="${pos[2]:-./${pos[1]}}"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
[[ "$lang" =~ ^(go|python|rust)$ ]] || { echo "new.sh: LANG must be go, python or rust" >&2; exit 2; }
[[ "$name" =~ ^[a-z][a-z0-9]*$ ]] || { echo "new.sh: NAME must be lowercase letters and digits, starting with a letter" >&2; exit 2; }
[[ "$name" != mcptemplate ]] || { echo "new.sh: choose a NAME other than mcptemplate" >&2; exit 2; }
[[ ! -e "$dest" ]] || { echo "new.sh: $dest exists; choose a new folder" >&2; exit 1; }
if [[ -z "$tag" ]]; then
    tag="$(git -C "$root" describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null)" \
        || { echo "new.sh: no v* tag in $root; pass --mcpkit TAG" >&2; exit 1; }
fi
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "new.sh: --mcpkit needs a tag like v1.2.3" >&2; exit 2; }

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
"$root/scripts/render-build.py" "$lang" "$name" "$tmp/build.sh" ${build_args[@]+"${build_args[@]}"}
gitignore="$tmp/.gitignore"
if ! curl -fsSL --connect-timeout 10 --max-time 30 \
    https://raw.githubusercontent.com/superkeyor/dockerapp/main/.gitignore -o "$gitignore" \
    || [[ ! -s "$gitignore" ]]; then
    echo "new.sh: could not download .gitignore from superkeyor/dockerapp" >&2
    exit 1
fi

upper="$(printf '%s' "$name" | tr '[:lower:]' '[:upper:]')"
mkdir -p "$(dirname "$dest")"
cp -R "$here/$lang" "$dest"
# Build output and caches are not part of a template.
rm -rf "$dest/target" "$dest/dist"
find "$dest" \( -name __pycache__ -o -name .DS_Store \) -prune -exec rm -rf {} +

# Rename the deepest paths first, so a renamed folder never hides one inside it.
find "$dest" -depth -name '*mcptemplate*' | while IFS= read -r path; do
    base="$(basename "$path")"
    mv "$path" "$(dirname "$path")/${base//mcptemplate/$name}"
done
find "$dest" -type f -print0 | xargs -0 perl -pi -e "s/mcptemplate/$name/g; s/MCPTEMPLATE/$upper/g; s/MCPKIT_TAG/$tag/g"

cp "$tmp/build.sh" "$dest/build.sh"
# dockerapp's .gitignore, then the template's own lines (already renamed), if it has any.
if [[ -s "$dest/.gitignore" ]]; then
    printf '\n# %s\n' "$name" >>"$gitignore"
    cat "$dest/.gitignore" >>"$gitignore"
fi
cp "$gitignore" "$dest/.gitignore"

# The new name changes line lengths: format again.
case "$lang" in
    python) python3 "$root/scripts/vendor.py" "$dest/$name/_mcpkit" >/dev/null ;;
    go)
        gofmt -w "$dest"
        (cd "$dest" && go mod tidy) || echo "new.sh: go mod tidy failed; run it in $dest once mcpkit $tag is on GitHub" >&2
        ;;
    rust)
        find "$dest/src" "$dest/tests" -name '*.rs' -exec rustfmt --edition 2024 {} +
        ;;
esac
echo "new.sh: created $dest ($lang, mcpkit $tag)"
