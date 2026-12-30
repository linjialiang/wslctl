#!/usr/bin/env bash
# Choose one version in the source commit, before any release host sees it.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
history=crates/engine/src/compatible-releases.txt
files=(Cargo.toml Cargo.lock "$history")
mode=${1:-}
fail() { echo "wslctl: $*" >&2; exit 1; }

case "$mode" in
    --staged)
        git rev-parse --verify -q HEAD >/dev/null || exit 0
        # Inspect both sides of renames, including moves out of product directories.
        if git diff --cached --quiet --no-renames -- crates assets catalog locales templates \
            .cargo Cargo.toml Cargo.lock rust-toolchain.toml \
            .github/workflows .cnb.yml .workflow scripts/ci .githooks scripts/release-version.sh \
            ':(exclude,glob)crates/*/tests/**' ':(exclude,glob)scripts/ci/**/*.test.mjs' \
            ':(exclude,glob)**/*.md'; then
            exit 0
        elif [[ $? != 1 ]]; then
            fail "Cannot inspect staged files."
        fi
        # A path-limited commit uses a second index that Git discards afterwards.
        [[ ${GIT_INDEX_FILE:-} != *next-index-* ]] || fail "Use git add and git commit without path arguments."
        ;;
    rc|stable)
        git diff --cached --quiet -- "${files[@]}" || fail "Commit or unstage pending version changes first."
        ;;
    *) fail "Usage: bash scripts/release-version.sh rc|stable" ;;
esac

workspace_version() {
    awk -F '"' '/^\[/ { workspace = /^\[workspace\.package\][[:space:]]*$/ }
        workspace && /^version[[:space:]]*=[[:space:]]*"/ { print $2 }'
}
previous=$(git show HEAD:Cargo.toml | workspace_version)
current=$(git show :Cargo.toml | workspace_version)
[[ $current =~ ^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$ ]] || fail "Invalid workspace version."
if [[ ! $previous =~ ^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$ ]]; then
    [[ $mode == --staged ]] && exit 0
    fail "Start from an existing release candidate."
fi
base=${BASH_REMATCH[1]}
number=${BASH_REMATCH[2]}
if [[ $current != "$previous" ]]; then
    # Keep an explicit release decision, including a promotion or a retried commit.
    next=$current
    if [[ $next == "$base"-rc.* ]]; then
        candidate=${next##*.}
        [[ $candidate =~ ^[1-9][0-9]*$ && $candidate -gt $number ]] || fail "RC numbers must increase."
    fi
elif [[ $mode == stable ]]; then
    next=$base
else
    next="$base-rc.$((number + 1))"
fi
git show-ref --verify --quiet "refs/tags/v$next" && fail "v$next already exists. Choose a new version."

git diff --quiet -- "${files[@]}" || fail "Unstaged version files. Stage or set aside those edits before continuing."
for file in "${files[@]}"; do
    [[ -f $file && ! -L $file ]] || fail "Expected regular file: $file"
done

# Prepare and validate every edit before touching the checkout. Preserve other
# dependency versions, staged manifest changes and Windows line endings.
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
awk -v next_version="$next" '
    /^\[/ { workspace = /^\[workspace\.package\][[:space:]]*$/ }
    workspace && /^version[[:space:]]*=[[:space:]]*"/ { sub(/"[^"]+"/, "\"" next_version "\"") }
    { print }
' Cargo.toml > "$tmp/manifest"
awk -F '"' -v old="$previous" -v target="$next" '
    /^name = "/ { name = $2 }
    /^version = "/ && name ~ /^wslctl-/ {
        if (seen[name]++ || ($2 != old && $2 != target)) exit 1
        sub(/"[^"]+"/, "\"" target "\"")
        count++
    }
    { print }
    END { if (count != 8) exit 1 }
' Cargo.lock > "$tmp/lock" || fail "Expected all eight wslctl packages at the workspace version in Cargo.lock."
cp "$history" "$tmp/history"
if [[ $next == "$base" || $next == "$base"-rc.* ]] && ! grep -Fxq "$previous" "$history"; then
    printf '%s\n' "$previous" >> "$tmp/history"
fi
for pair in "manifest:Cargo.toml" "lock:Cargo.lock" "history:$history"; do
    src=$tmp/${pair%%:*}
    dst=${pair#*:}
    if ! cmp -s "$src" "$dst"; then cat "$src" > "$dst"; fi
done
if [[ $mode == --staged ]]; then
    git add -- "${files[@]}"
fi
echo "wslctl version: $previous -> $next"
