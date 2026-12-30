#!/usr/bin/env bash
# Source only on disposable Debian/Ubuntu x86-64 workers. Local builds use resources.mjs.
set -euo pipefail
[[ "$(uname -sm)" == 'Linux x86_64' ]] || { echo "Expected a Linux x86_64 worker" >&2; exit 1; }
admin=()
if (( EUID != 0 )); then
    admin=(sudo -n)
fi
"${admin[@]}" apt-get -o Acquire::Retries=3 update
"${admin[@]}" env DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y --no-install-recommends \
    ca-certificates git curl build-essential pkg-config clang llvm gcc-mingw-w64-x86-64 \
    binutils-mingw-w64-x86-64 musl-tools zip unzip xz-utils fonts-noto-cjk libfontconfig1-dev

tools_dir="$PWD/.tools/ci"
mkdir -p "$tools_dir"
export PATH="$tools_dir/bin:${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# Leave room for both cross targets on hosted workers.
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

download_checked() {
    curl -q --proto '=https' --proto-redir '=https' -fsSL --retry 3 --max-time 300 "$1" -o "$2"
    printf '%s  %s\n' "$3" "$2" | sha256sum -c -
}

if ! command -v rustup >/dev/null; then
    download_checked "${RUSTUP_UPDATE_ROOT:-https://static.rust-lang.org/rustup}/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init" \
        "$tools_dir/rustup-init" 20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c
    chmod +x "$tools_dir/rustup-init"
    "$tools_dir/rustup-init" -y --profile minimal --no-modify-path --default-toolchain none
fi
channel="$(awk -F '"' '/^channel *=/ { print $2 }' rust-toolchain.toml)"
[[ "$channel" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid Rust channel" >&2; exit 1; }
rustup toolchain install "$channel" --profile minimal --no-self-update \
    --component rustfmt,clippy --target x86_64-unknown-linux-musl,x86_64-pc-windows-gnu,x86_64-pc-windows-msvc
rustup show active-toolchain
[[ "$(rustc --version)" == "rustc $channel "* ]] || { echo "Expected Rust $channel" >&2; exit 1; }
for tool in x86_64-w64-mingw32-gcc x86_64-w64-mingw32-windres clang llvm-ar llvm-rc; do
    command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 1; }
done

if [[ "$(node --version 2>/dev/null || true)" != v24.24.0 ]]; then
    download_checked "${WSLCTL_NODE_DIST:-https://nodejs.org/dist}/v24.24.0/node-v24.24.0-linux-x64.tar.xz" \
        "$tools_dir/node.tar.xz" e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17
    tar -xJf "$tools_dir/node.tar.xz" --strip-components=1 -C "$tools_dir"
fi
npm install --prefix "$tools_dir" --global --ignore-scripts --no-audit --no-fund \
    "$(node -p "require('./package.json').packageManager")"
