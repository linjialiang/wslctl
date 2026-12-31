import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

test("both Gitee GCC tasks request 2C4G in the step strategy", () => {
  for (const mode of ["release", "validate"]) {
    const workflow = readFileSync(".workflow/" + mode + ".yml", "utf8").replaceAll("\r\n", "\n");
    const gcc = workflow.match(/^( *)- step: build@gcc\n((?:\1  .+\n)+)/m);
    assert.ok(gcc, mode);
    const body = gcc[2].trimEnd().split("\n").map(line => line.slice(gcc[1].length + 2));
    assert.ok(body.includes("name: " + mode));
    const index = body.indexOf("strategy:");
    assert.ok(index >= 0, mode);
    assert.deepEqual(body.slice(index + 1, index + 5), [
      '  retry: "0"', "  resource:", '    cpu: "2"', '    memory: "4"',
    ]);
  }
});

function giteeLimits(t, files) {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-limits-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  for (const dir of ["cpu", "cpu,cpuacct", "memory"]) mkdirSync(join(cwd, dir));
  for (const [file, value] of Object.entries(files)) writeFileSync(join(cwd, file), value + "\n");
  const result = spawnSync("bash", ["-euo", "pipefail", "-c", 'source "$1"; gitee_report_limits "$PWD"',
    "test", resolve("scripts/ci/setup/gitee-tools.sh")], { cwd, encoding: "utf8", env: { PATH: "/usr/bin:/bin" } });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, "");
  assert.doesNotMatch(result.stderr, /private-fixture/);
  return result.stderr;
}

test("Gitee reports cgroup v2 limits and warns without failing for either undersized resource", (t) => {
  const report = (cpu, memory) => giteeLimits(t, { "cpu.max": cpu, "memory.max": memory });
  const exact = report("200000 100000", 4294967296);
  assert.match(exact, /cpu: 2, memory: 4Gi/);
  assert.doesNotMatch(exact, /WARNING/);
  assert.match(report("75000 50000", 4294967296), /cpu: 1\.5, memory: 4Gi\n.*WARNING/);
  assert.match(report("max 100000", 2147483648), /cpu: unlimited, memory: 2Gi\n.*WARNING/);
  assert.match(report("200000 100000", "max"), /cpu: 2, memory: unlimited/);
});

test("Gitee detects legacy cgroup limits and tolerates missing or malformed counters", (t) => {
  const legacy = (quota, bytes) => giteeLimits(t, {
    "cpu/cpu.cfs_quota_us": quota, "cpu/cpu.cfs_period_us": 100000, "memory/memory.limit_in_bytes": bytes,
  });
  assert.match(legacy(100000, 2147483648), /cpu: 1, memory: 2Gi\n.*WARNING/);
  const combined = giteeLimits(t, { "cpu,cpuacct/cpu.cfs_quota_us": 50000, "cpu,cpuacct/cpu.cfs_period_us": 100000 });
  assert.match(combined, /cpu: 0\.5, memory: unknown\n.*WARNING/);
  const unlimited = legacy(-1, "9223372036854771712");
  assert.match(unlimited, /cpu: unlimited, memory: unlimited/);
  assert.doesNotMatch(unlimited, /WARNING/);
  for (const files of [{}, { "cpu.max": "100000 0", "memory.max": "private-fixture" }]) {
    const unknown = giteeLimits(t, files);
    assert.match(unknown, /cpu: unknown, memory: unknown/);
    assert.doesNotMatch(unknown, /WARNING/);
  }
});

test("Gitee Go imports only the release token and supplies a local repository default", () => {
  const release = readFileSync(".workflow/release.yml", "utf8");
  const validate = readFileSync(".workflow/validate.yml", "utf8");
  for (const workflow of [release, validate]) {
    assert.ok(/^  stepTimeout: 120\s*$/m.test(workflow));
  }
  // A same-named TEXT variable can shadow the encrypted common variable.
  assert.equal(release.match(/\bWSLCTL_GITEE_TOKEN\b/g)?.length, 1);
  assert.ok(/^ref_variable:\s+- WSLCTL_GITEE_TOKEN\s*$/m.test(release));
  assert.equal(release.match(/\bWSLCTL_GITEE_REPO\b/g)?.length, 1);
  assert.ok(/^variables:\s+WSLCTL_GITEE_REPO:\s+type: TEXT\s+default: ["']?[\w.-]+\/[\w.-]+["']?\s*$/m.test(release));
  assert.ok(!validate.includes("WSLCTL_GITEE_TOKEN"));
});

// Exercise the real shell entrypoint with stand-ins for host setup, compilation and network writes.
test("only the publisher for a successful main build receives its own credentials", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-pipeline-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  for (const dir of ["setup", "build", "package", "publish"]) {
    mkdirSync(join(cwd, "scripts/ci", dir), { recursive: true });
  }
  const noSecrets = '[[ -z "${CNB_TOKEN:-}${TWINE_PASSWORD:-}${WSLCTL_GITEE_TOKEN:-}${GH_TOKEN:-}${GITHUB_TOKEN:-}" ]]';
  writeFileSync(join(cwd, "scripts/ci/setup/linux.sh"), noSecrets);
  writeFileSync(join(cwd, "scripts/ci/package/files.mjs"), `
    import assert from "node:assert/strict";
    for (const key of ["GH_TOKEN", "GITHUB_TOKEN", "WSLCTL_GITEE_TOKEN", "CNB_TOKEN", "TWINE_PASSWORD"]) {
      assert.equal(process.env[key], undefined);
    }
    console.log("preflight", process.argv[2]);
    process.exitCode = Number(process.env.PREFLIGHT_STATUS);
  `);
  writeFileSync(join(cwd, "scripts/ci/build/validate.sh"), `set -eu
${noSecrets}
[[ "$WSLCTL_CI_PLATFORM" == "$EXPECTED_PLATFORM" ]]
echo validate
exit "$VALIDATE_STATUS"`);
  writeFileSync(join(cwd, "scripts/ci/package/bundle.mjs"), `
    import assert from "node:assert/strict";
    for (const key of ["GH_TOKEN", "GITHUB_TOKEN", "WSLCTL_GITEE_TOKEN", "CNB_TOKEN", "TWINE_PASSWORD"]) {
      assert.equal(process.env[key], undefined);
    }
    console.log("bundle", process.argv[2]);
    process.exitCode = Number(process.env.BUNDLE_STATUS);
  `);
  writeFileSync(join(cwd, "scripts/ci/publish/release.mjs"), `
    import assert from "node:assert/strict";
    const platform = process.argv[2];
    assert.equal(process.env.WSLCTL_GITEE_TOKEN, platform === "gitee" ? "gitee-only" : undefined);
    assert.equal(process.env.CNB_TOKEN, platform === "cnb" ? "cnb-only" : undefined);
    assert.equal(process.env.TWINE_PASSWORD, undefined);
    console.log("publish", platform);
  `);
  function run(mode, platform, validation = 0, bundle = 0, preflight = 0, invalid = "", value = "") {
    const result = spawnSync("bash", [resolve("scripts/ci/build/pipeline.sh"), mode, platform], {
      cwd, encoding: "utf8", env: {
        PATH: process.env.PATH, VALIDATE_STATUS: String(validation), BUNDLE_STATUS: String(bundle),
        EXPECTED_PLATFORM: platform, WSLCTL_CI_PLATFORM: "untrusted",
        WSLCTL_GITEE_TOKEN: "gitee-only", CNB_TOKEN: "cnb-only", TWINE_PASSWORD: "cnb-only",
        GH_TOKEN: "gh-only", GITHUB_TOKEN: "gh-only", WSLCTL_GITEE_REPO: "a/b",
        PREFLIGHT_STATUS: String(preflight), ...(invalid ? { [invalid]: value } : {}),
      },
    });
    assert.equal(result.status, invalid ? 1 : preflight || validation || bundle, result.stderr);
    if (platform === "gitee") assert.match(result.stderr, /elapsed \d+s/);
    if (invalid) assert.match(result.stderr, new RegExp((value ? "Invalid " : "Missing ") + invalid));
    if (result.status) assert.match(result.stderr, new RegExp("failed \\(exit " + result.status + "\\)"));
    assert.doesNotMatch(result.stdout + result.stderr, /-only/);
    return result.stdout.trim().split("\n").filter(Boolean);
  }
  for (const platform of ["github", "gitee", "cnb"]) {
    assert.deepEqual(run("validate", platform), ["validate", "bundle --local"]);
    const preflight = "preflight " + platform;
    assert.deepEqual(run("release", platform, 0, 0, 4), [preflight]);
    assert.deepEqual(run("release", platform, 2), [preflight, "validate"]);
    assert.deepEqual(run("release", platform, 0, 3), [preflight, "validate", "bundle " + platform]);
    const output = run("release", platform);
    assert.deepEqual(output.slice(0, 3), [preflight, "validate", "bundle " + platform]);
    if (platform === "github") assert.match(output[3], /GitHub publish job/);
    else assert.equal(output[3], "publish " + platform);
  }
  assert.deepEqual(run("release", "gitee", 0, 0, 0, "WSLCTL_GITEE_TOKEN"), []);
  for (const token of ["gitee-only\n", "Bearer gitee-only", "$WSLCTL_GITEE_TOKEN", "${WSLCTL_GITEE_TOKEN}"]) {
    assert.deepEqual(run("release", "gitee", 0, 0, 0, "WSLCTL_GITEE_TOKEN", token), []);
  }
  assert.deepEqual(run("release", "gitee", 0, 0, 0, "WSLCTL_GITEE_REPO"), []);
  assert.deepEqual(run("release", "cnb", 0, 0, 0, "CNB_TOKEN"), []);
});

test("Gitee preflight reports the failing gate without exposing environment values or Git errors", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-gitee-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  writeFileSync(join(cwd, "Cargo.toml"), '[workspace.package]\nversion = "1.0.0"\n');
  writeFileSync(join(cwd, "git"), `#!/bin/sh
if [ "$1" = "$FAIL" ]; then
  echo "private-fixture" >&2
  exit 1
fi
case "$1" in
  remote) echo "$ORIGIN" ;;
  rev-parse) echo "$REVISION" ;;
  diff) exit 0 ;;
  *) exit 2 ;;
esac
`, { mode: 0o700 });
  const commit = "b".repeat(40);
  const env = {
    PATH: cwd + ":" + process.env.PATH,
    GITEE_BRANCH: "refs/heads/main", GITEE_COMMIT: commit, REVISION: commit,
    WSLCTL_GITEE_REPO: "owner/repo", GITEE_REPO: "wslctl（WSL 管家）",
    ORIGIN: "https://ci:private-fixture@gitee.com/owner/repo.git",
  };
  for (const [override, expected] of [
    [{ GITEE_BRANCH: "private-fixture" }, /GITEE_BRANCH/],
    [{ GITEE_SOURCE_COMMIT: "private-fixture" }, /pull request/],
    [{ GITEE_TAG: "private-fixture" }, /GITEE_TAG/],
    [{ GITEE_COMMIT: "private-fixture" }, /GITEE_COMMIT/],
    [{ WSLCTL_GITEE_REPO: "https://gitee.com/private-fixture/repo" }, /Set WSLCTL_GITEE_REPO/],
    [{ GITEE_REPO: "" }, /Missing GITEE_REPO/],
    [{ GITEE_REPO: "private-fixture/repo" }, /GITEE_REPO differs/],
    [{ ORIGIN: env.ORIGIN.replace("/owner/", "/other/") }, /origin differs/],
    [{ FAIL: "remote" }, /Cannot read origin/],
    [{ FAIL: "rev-parse" }, /Cannot read HEAD/],
    [{ REVISION: "a".repeat(40) }, /commit differ/],
    [{ FAIL: "diff" }, /tracked changes/],
    [{}, null],
  ]) {
    const result = spawnSync(process.execPath, [resolve("scripts/ci/package/files.mjs"), "gitee"], {
      cwd, encoding: "utf8", env: { ...env, ...override },
    });
    assert.doesNotMatch(result.stdout + result.stderr, /private-fixture/);
    assert.equal(result.status, expected ? 1 : 0, result.stderr);
    if (expected) assert.match(result.stderr, expected);
    else assert.match(result.stdout, /Verified main push for v1.0.0/);
  }
});
