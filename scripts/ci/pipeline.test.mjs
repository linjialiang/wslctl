import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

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
