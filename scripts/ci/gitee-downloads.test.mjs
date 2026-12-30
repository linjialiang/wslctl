import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

const { packageManager } = JSON.parse(readFileSync("package.json", "utf8"));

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
      if [[ $3 == https://upstream/file ]]; then
        printf ok > "$2"
        return
      fi
      printf partial > "$2"
      case "$scenario" in
        offline) return 28 ;;
        tls) return 60 ;;
        corrupt) return 0 ;;
      esac
    }
    digest=$(printf ok | sha256sum | cut -d' ' -f1)
    gitee_archive tool archive "$digest" file https://upstream https://mirror "$custom"
  `;
  const retry = simulate(t, script, "offline");
  assert.equal(retry.status, 0, retry.stderr);
  assert.match(retry.stderr, /tool \(mirror\).*curl 28.*tool \(upstream\)/s);
  for (const [scenario, custom] of [["tls"], ["corrupt"], ["offline", "https://private-fixture"]]) {
    const failure = simulate(t, script, scenario, custom);
    assert.equal(failure.status, 1, failure.stderr);
    assert.doesNotMatch(failure.stderr, /upstream/);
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
    npm() { [[ "$*" == *"--offline --ignore-scripts"* ]]; }
    timeout() {
      [[ "$*" == *"300s pnpm fetch --frozen-lockfile --ignore-scripts"* ]] || return 91
      echo private-fixture
      if [[ $npm_config_registry == https://registry.npmmirror.com ]]; then
        echo "$scenario"
        return 1
      fi
      [[ $npm_config_registry == https://registry.npmjs.org ]]
    }
    gitee_pnpm_setup "$packageManager"
    [[ $npm_config_offline == true ]]
  `;
  const retry = simulate(t, script, "ERR_PNPM_FETCH_503");
  assert.equal(retry.status, 0, retry.stderr);
  assert.match(retry.stderr, /Docs \(npm\) completed/);
  for (const scenario of ["ERR_PNPM_TARBALL_INTEGRITY", "ERR_PNPM_OUTDATED_LOCKFILE"]) {
    const failure = simulate(t, script, scenario);
    assert.equal(failure.status, 1, failure.stderr);
    assert.doesNotMatch(failure.stderr, /Docs \(npm\)/);
  }
});
