#!/usr/bin/env bash
set -euo pipefail

node scripts/ci/setup/resources.mjs
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="${CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER:-$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld}"
cargo build --release --locked -p wslctl-agent --target x86_64-unknown-linux-musl
export WSLCTL_AGENT="$(realpath "${CARGO_TARGET_DIR:-target}/x86_64-unknown-linux-musl/release/wslctl-agent")"
readelf -h "$WSLCTL_AGENT"
if readelf -l "$WSLCTL_AGENT" | grep 'INTERP'; then
    echo 'The Linux agent must be statically linked.' >&2
    exit 1
fi
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS:-} -C link-arg=-Wl,--no-insert-timestamp"
cargo build --release --locked -p wslctl-app --bins --target x86_64-pc-windows-gnu
