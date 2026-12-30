#!/usr/bin/env bash
set -euo pipefail

echo "Verify resources and CI scripts"
node scripts/ci/setup/resources.mjs
node --test scripts/ci/*.test.mjs
echo "Check and test the Rust workspace"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
echo "Build and check the handbook"
if [[ ${WSLCTL_CI_PLATFORM:-} == gitee ]]; then
    # Use the prefetched platform packages without dependency install-time downloads.
    pnpm install --frozen-lockfile --offline --ignore-scripts
else
    pnpm install --frozen-lockfile
fi
pnpm docs:check
pnpm docs:build
echo "Build the Linux agent and Windows x64 executables"
bash scripts/ci/build/windows.sh
echo "Check the Windows MSVC target"
export WSLCTL_AGENT="$(realpath "${CARGO_TARGET_DIR:-target}/x86_64-unknown-linux-musl/release/wslctl-agent")"
export CC_x86_64_pc_windows_msvc="${CC_x86_64_pc_windows_msvc:-clang}"
export AR_x86_64_pc_windows_msvc="${AR_x86_64_pc_windows_msvc:-llvm-ar}"
export CFLAGS_x86_64_pc_windows_msvc="${CFLAGS_x86_64_pc_windows_msvc:--fgnuc-version=4.2.1 -nostdlibinc -DRING_CORE_NOSTDLIBINC=1}"
cargo check --workspace --all-targets --locked --target x86_64-pc-windows-msvc
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
