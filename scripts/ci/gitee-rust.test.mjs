import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

// Stub every network operation. Only the selected Cargo home gets a cache marker.
function setup(t, failures = {}, configured = false) {
  const cwd = mkdtempSync(join(tmpdir(), "gitee-rust-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const home = join(cwd, "runner");
  mkdirSync(home);
  const config = join(home, "config.toml");
  const settings = {
    build: "[build]\njobs = 2\n[net]\noffline = false",
    offline: "net.offline = true",
    true: '[source.crates-io]\nreplace-with = "private-fixture"',
  }[configured];
  if (configured) writeFileSync(config, settings);
  const result = spawnSync("bash", ["-c", `
set -euo pipefail
tools_dir="$PWD/.tools/ci"
mkdir -p "$tools_dir"
rust_install=(rustup toolchain install 1.90.0 --no-self-update)
timeout() {
    [[ $1 == --kill-after=10s && ( "$2 $3" == "600s rustup" || "$2 $3" == "300s cargo" ) ]] || return 91
    shift 2
    "$@"
}
simulate() {
    echo "$1" >> trace
    case "\${!1:-}" in
        slow) return 124 ;;
        down) echo "failed to download https://repo.invalid/?private-fixture" >&2; return 1 ;;
        bad) echo "checksum mismatch while fetching private-fixture" >&2; return 1 ;;
        stale) echo "the lock file private-fixture needs to be updated" >&2; return 101 ;;
    esac
}
rustup() {
    [[ "$*" == "toolchain install 1.90.0 --no-self-update" ]] || return 92
    case "$RUSTUP_DIST_SERVER" in
        https://rsproxy.cn) simulate RUST_MIRROR ;;
        https://mirrors.cloud.tencent.com/rustup) simulate RUST_TENCENT ;;
        https://static.rust-lang.org) simulate RUST_OFFICIAL ;;
        https://private-fixture) simulate RUST_CUSTOM ;;
        *) return 93 ;;
    esac
}
cargo() {
    if [[ "$1" == build ]]; then
        [[ $CARGO_NET_OFFLINE == true && -f "$CARGO_HOME/fetched" ]]
        return
    fi
    [[ "$*" == "fetch --locked --target x86_64-unknown-linux-gnu --target x86_64-unknown-linux-musl --target x86_64-pc-windows-gnu --target x86_64-pc-windows-msvc" ]] || return 94
    if [[ $CARGO_HOME == "$tools_dir/"* ]]; then
        if [[ -f "$HOME/runner/config.toml" ]]; then
            grep -Fq '[build]' "$CARGO_HOME/config.toml" || return 95
        fi
        case "$(<"$CARGO_HOME/config.toml")" in
            *sparse+https://rsproxy.cn/index/*) simulate CARGO_MIRROR || return $? ;;
            *sparse+https://mirrors.ustc.edu.cn/crates.io-index/*) simulate CARGO_USTC || return $? ;;
            *) return 95 ;;
        esac
    elif [[ -e "$CARGO_HOME/config.toml" ]]; then
        simulate CARGO_CUSTOM || return $?
    else
        simulate CARGO_OFFICIAL || return $?
    fi
    touch "$CARGO_HOME/fetched"
}
source "$1"
gitee_rust_setup 1.90.0
cargo build
`, "test", resolve("scripts/ci/setup/gitee-tools.sh")], {
    cwd, encoding: "utf8",
    env: { PATH: "/usr/bin:/bin", HOME: cwd, CARGO_HOME: home, ...failures,
      ...(configured === true ? { RUSTUP_DIST_SERVER: "https://private-fixture" } : {}) },
  });
  assert.doesNotMatch(result.stderr + result.stdout, /private-fixture/);
  if (configured) assert.equal(readFileSync(config, "utf8"), settings);
  return { status: result.status, trace: readFileSync(join(cwd, "trace"), "utf8").trim().split("\n") };
}

test("Gitee prefers rsproxy and keeps the selected cache offline for builds", (t) => {
  assert.deepEqual(setup(t), { status: 0, trace: ["RUST_MIRROR", "CARGO_MIRROR"] });
  assert.deepEqual(setup(t, {}, "build"), { status: 0, trace: ["RUST_MIRROR", "CARGO_MIRROR"] });
  assert.deepEqual(setup(t, {}, "offline"), { status: 0, trace: ["RUST_MIRROR", "CARGO_CUSTOM"] });
  assert.deepEqual(setup(t, {}, true), { status: 0, trace: ["RUST_CUSTOM", "CARGO_CUSTOM"] });
});

test("Gitee tries Tencent Rust and USTC Cargo before using upstream registries", (t) => {
  const trace = ["RUST_MIRROR", "RUST_TENCENT", "RUST_OFFICIAL", "CARGO_MIRROR", "CARGO_USTC", "CARGO_OFFICIAL"];
  const primary = { RUST_MIRROR: "slow", CARGO_MIRROR: "down" };
  assert.deepEqual(setup(t, primary), { status: 0, trace: ["RUST_MIRROR", "RUST_TENCENT", "CARGO_MIRROR", "CARGO_USTC"] });
  const failures = { ...primary, RUST_TENCENT: "down", CARGO_USTC: "slow" };
  assert.deepEqual(setup(t, failures), { status: 0, trace });
  assert.deepEqual(setup(t, { ...failures, CARGO_OFFICIAL: "slow" }), { status: 1, trace });
  assert.deepEqual(setup(t, { ...failures, RUST_OFFICIAL: "down" }), { status: 1, trace: trace.slice(0, 3) });
});

test("Rust verification, lockfile and explicit source failures never try an alternative", (t) => {
  assert.deepEqual(setup(t, { RUST_MIRROR: "bad" }), { status: 1, trace: ["RUST_MIRROR"] });
  for (const failure of ["bad", "stale"]) {
    assert.deepEqual(setup(t, { CARGO_MIRROR: failure }), { status: 1, trace: ["RUST_MIRROR", "CARGO_MIRROR"] });
  }
  assert.deepEqual(setup(t, { CARGO_CUSTOM: "down" }, true), { status: 1, trace: ["RUST_CUSTOM", "CARGO_CUSTOM"] });
});
