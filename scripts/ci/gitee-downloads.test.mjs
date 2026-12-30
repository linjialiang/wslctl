import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

const { packageManager } = JSON.parse(readFileSync("package.json", "utf8"));

test("Gitee lockfiles use dependencies that can be fetched through the configured registries", () => {
  // Cargo records a logical crates.io ID even when a sparse mirror supplies the bytes.
  const cargo = readFileSync("Cargo.lock", "utf8");
  const sources = [...cargo.matchAll(/^source = "(.+)"$/gm)].map(match => match[1]);
  assert.ok(sources.length && sources.every(source => source === "registry+https://github.com/rust-lang/crates.io-index"),
    "Review mirror support before adding a direct Git or alternate Cargo source");
  const pnpm = readFileSync("pnpm-lock.yaml", "utf8");
  assert.ok(!/(?:https?|git\+\w+|git|ssh):\/\/|git@/.test(pnpm),
    "Review direct pnpm downloads that bypass the selected registry");
});

test("Only Gitee installs prefetched document dependencies offline without lifecycle scripts", () => {
  for (const platform of ["gitee", "github", "cnb", ""]) {
    const result = spawnSync("/bin/bash", ["-c", `
      node() { :; }
      cargo() { :; }
      pnpm() { echo "pnpm $*"; exit 42; }
      source "$1"
    `, "test", resolve("scripts/ci/build/validate.sh")], {
      encoding: "utf8", env: { PATH: "/nonexistent", WSLCTL_CI_PLATFORM: platform },
    });
    assert.equal(result.status, 42, result.stderr);
    assert.equal(result.stdout.trim().split("\n").at(-1), "pnpm install --frozen-lockfile" +
      (platform === "gitee" ? " --offline --ignore-scripts" : ""));
  }
});

function simulate(t, script, scenario, custom = "") {
  const cwd = mkdtempSync(join(tmpdir(), "gitee-download-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const result = spawnSync("/bin/bash", ["-euo", "pipefail", "-c",
    'tools_dir=$PWD\nsource "$1"\n' + script, "test", resolve("scripts/ci/setup/gitee-tools.sh")], {
    cwd, encoding: "utf8", timeout: 10000,
    env: { PATH: "/usr/bin:/bin", HOME: cwd, scenario, custom, packageManager },
  });
  assert.ifError(result.error);
  assert.doesNotMatch(result.stderr + result.stdout, /private-fixture/);
  return result;
}

test("Gitee retries interrupted tool archives but stops on a bad digest, TLS or explicit source failure", (t) => {
  const script = `
    curl() {
      [[ "$*" == *"--proto =https --proto-redir =https"* && "$*" == *"--max-time 180"* ]] || return 91
      while [[ $1 != --output ]]; do shift; done
      if [[ $3 == https://upstream/file || ( $3 == https://backup/file && $scenario == retry ) ]]; then
        printf ok > "$2"
        return
      fi
      printf partial > "$2"
      case "$scenario" in
        offline|retry) return 28 ;;
        tls) return 60 ;;
        corrupt) return 0 ;;
      esac
    }
    digest=$(printf ok | sha256sum | cut -d' ' -f1)
    gitee_archive tool archive "$digest" file https://upstream https://mirror "$custom" https://backup
  `;
  const backup = simulate(t, script, "retry");
  assert.equal(backup.status, 0, backup.stderr);
  assert.match(backup.stderr, /tool \(mirror\).*tool \(backup\)/s);
  assert.doesNotMatch(backup.stderr, /upstream/);
  const retry = simulate(t, script, "offline");
  assert.equal(retry.status, 0, retry.stderr);
  assert.match(retry.stderr, /tool \(mirror\).*curl 28.*tool \(backup\).*tool \(upstream\)/s);
  for (const [scenario, custom] of [["tls"], ["corrupt"], ["offline", "https://private-fixture"]]) {
    const failure = simulate(t, script, scenario, custom);
    assert.equal(failure.status, 1, failure.stderr);
    assert.doesNotMatch(failure.stderr, /backup|upstream/);
  }
  const unsafe = simulate(t, script, "offline", "https://private-fixture@host");
  assert.equal(unsafe.status, 1);
  assert.doesNotMatch(unsafe.stderr, /curl/);
});

test("Gitee installs the pinned pnpm offline and retries only registry outages", (t) => {
  const script = `
    gitee_archive() {
      [[ $1 == pnpm && $3 =~ ^[0-9a-f]{64}$ && $4 == pnpm/-/pnpm-10.33.0.tgz ]]
    }
    npm() {
      [[ "$*" == *"--offline --ignore-scripts"* && $npm_config_registry == https://registry.npmmirror.com &&
          $npm_config_audit == false && $npm_config_update_notifier == false && $COREPACK_ENABLE_NETWORK == 0 ]]
    }
    timeout() {
      [[ "$*" == *"300s pnpm fetch --frozen-lockfile --ignore-scripts"* ]] || return 91
      [[ $npm_config_manage_package_manager_versions == false ]] || return 92
      echo private-fixture
      if [[ $npm_config_registry == https://registry.npmmirror.com ]]; then
        echo "$scenario"
        return 1
      fi
      if [[ $npm_config_registry == https://mirrors.cloud.tencent.com/npm/ ]]; then
        [[ $scenario != ERR_PNPM_FETCH_503 ]] || return 124
        return 0
      fi
      [[ $npm_config_registry == https://registry.npmjs.org ]]
    }
    gitee_pnpm_setup "$packageManager"
    [[ $npm_config_offline == true ]]
  `;
  const backup = simulate(t, script, "ETIMEDOUT");
  assert.equal(backup.status, 0, backup.stderr);
  assert.match(backup.stderr, /Docs \(tencent\) completed/);
  assert.doesNotMatch(backup.stderr, /Docs \(npm\)/);
  const retry = simulate(t, script, "ERR_PNPM_FETCH_503");
  assert.equal(retry.status, 0, retry.stderr);
  assert.match(retry.stderr, /Docs \(npm\) completed/);
  for (const scenario of ["ERR_PNPM_TARBALL_INTEGRITY", "ERR_PNPM_OUTDATED_LOCKFILE"]) {
    const failure = simulate(t, script, scenario);
    assert.equal(failure.status, 1, failure.stderr);
    assert.doesNotMatch(failure.stderr, /Docs \((npm|tencent)\)/);
  }
});

test("Gitee respects an uppercase npm registry override without disclosing it or trying public registries", (t) => {
  const result = simulate(t, `
    export NPM_CONFIG_REGISTRY=https://private-fixture/registry/
    gitee_archive() { [[ $7 == "$npm_config_registry" ]]; }
    npm() { [[ $npm_config_registry == https://private-fixture/registry/ ]]; }
    timeout() { echo "$npm_config_registry"; return 124; }
    gitee_pnpm_setup "$packageManager"
  `, "");
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Docs \(configured\)/);
  assert.doesNotMatch(result.stderr, /Docs \((npmmirror|tencent|npm)\)/);
});
