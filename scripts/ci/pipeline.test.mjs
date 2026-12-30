import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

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
  function run(mode, platform, validation = 0, bundle = 0, preflight = 0, missing = "") {
    const result = spawnSync("bash", [resolve("scripts/ci/build/pipeline.sh"), mode, platform], {
      cwd, encoding: "utf8", env: {
        PATH: process.env.PATH, VALIDATE_STATUS: String(validation), BUNDLE_STATUS: String(bundle),
        WSLCTL_GITEE_TOKEN: "gitee-only", CNB_TOKEN: "cnb-only", TWINE_PASSWORD: "cnb-only",
        GH_TOKEN: "gh-only", GITHUB_TOKEN: "gh-only", WSLCTL_GITEE_REPO: "a/b",
        PREFLIGHT_STATUS: String(preflight), ...(missing ? { [missing]: "" } : {}),
      },
    });
    assert.equal(result.status, missing ? 1 : preflight || validation || bundle, result.stderr);
    if (missing) assert.match(result.stderr, new RegExp("Missing " + missing));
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
  assert.deepEqual(run("release", "gitee", 0, 0, 0, "WSLCTL_GITEE_REPO"), []);
  assert.deepEqual(run("release", "cnb", 0, 0, 0, "CNB_TOKEN"), []);
});
