#!/usr/bin/env bash
# Source only on disposable Debian/Ubuntu x86-64 workers. Local builds use resources.mjs.
set -euo pipefail
[[ "$(uname -sm)" == 'Linux x86_64' ]] || { echo "Expected a Linux x86_64 worker" >&2; exit 1; }
admin=()
if (( EUID != 0 )); then
    admin=(sudo -n)
fi
packages=(ca-certificates git curl build-essential pkg-config clang llvm gcc-mingw-w64-x86-64
    binutils-mingw-w64-x86-64 musl-tools zip unzip xz-utils fonts-noto-cjk libfontconfig1-dev)
if [[ ${platform:-} == gitee ]]; then
    source scripts/ci/setup/gitee-tools.sh
    gitee_report_limits /sys/fs/cgroup
    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}"
    echo "[gitee] Cargo build jobs: $CARGO_BUILD_JOBS" >&2
    distro=$(source /etc/os-release; echo "$ID:${VERSION_CODENAME:-}")
    source scripts/ci/setup/gitee-apt.sh
    PATH="/usr/lib/apt:$PATH" gitee_apt_install "${distro%:*}" "${distro#*:}" "${packages[@]}"
else
    "${admin[@]}" apt-get -o Acquire::Retries=3 update
    "${admin[@]}" env DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y --no-install-recommends "${packages[@]}"
fi

tools_dir="$PWD/.tools/ci"
mkdir -p "$tools_dir"
export PATH="$tools_dir/bin:${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
# Leave room for both cross targets on hosted workers.
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

download_checked() {
    if [[ ${platform:-} == gitee ]]; then
        gitee_archive "$@"
    else
        curl -q --proto '=https' --proto-redir '=https' -fsSL --retry 3 --max-time 300 "${7:-$5}/$4" -o "$2"
        printf '%s  %s\n' "$3" "$2" | sha256sum -c -
    fi
}

if ! command -v rustup >/dev/null; then
    download_checked rustup "$tools_dir/rustup-init" 20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c \
        archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init https://static.rust-lang.org/rustup \
        https://rsproxy.cn/rustup "${RUSTUP_UPDATE_ROOT:-}" https://mirrors.cloud.tencent.com/rustup/rustup
    chmod +x "$tools_dir/rustup-init"
    "$tools_dir/rustup-init" -y --profile minimal --no-modify-path --default-toolchain none
fi
channel="$(awk -F '"' '/^channel *=/ { print $2 }' rust-toolchain.toml)"
[[ "$channel" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid Rust channel" >&2; exit 1; }
rust_install=(rustup toolchain install "$channel" --profile minimal --no-self-update
    --component rustfmt,clippy --target x86_64-unknown-linux-musl,x86_64-pc-windows-gnu,x86_64-pc-windows-msvc)
if [[ ${platform:-} == gitee ]]; then
    gitee_rust_setup "$channel"
else
    "${rust_install[@]}"
fi
rustup show active-toolchain
[[ "$(rustc --version)" == "rustc $channel "* ]] || { echo "Expected Rust $channel" >&2; exit 1; }
for tool in x86_64-w64-mingw32-gcc x86_64-w64-mingw32-windres clang llvm-ar llvm-rc; do
    command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 1; }
done

if [[ "$(node --version 2>/dev/null || true)" != v24.24.0 ]]; then
    download_checked Node "$tools_dir/node.tar.xz" e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17 \
        v24.24.0/node-v24.24.0-linux-x64.tar.xz https://nodejs.org/dist \
        https://npmmirror.com/mirrors/node "${WSLCTL_NODE_DIST:-}" https://mirrors.cloud.tencent.com/nodejs-release
    tar -xJf "$tools_dir/node.tar.xz" --strip-components=1 -C "$tools_dir"
fi
package_manager=$(node -p "require('./package.json').packageManager")
if [[ ${platform:-} == gitee ]]; then
    gitee_pnpm_setup "$package_manager"
else
    npm install --prefix "$tools_dir" --global --ignore-scripts --no-audit --no-fund "$package_manager"
fi
