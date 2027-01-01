import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync,
  statSync, symlinkSync, truncateSync, unlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";

const { versions } = JSON.parse(readFileSync("catalog/base.json")).items.find(item => item.id === "fnm");
const vendor = `scripts/ci/vendor/fnm-v${versions.fnm}-linux-x64.zip`;
const upstream = `https://github.com/Schniz/fnm/releases/download/v${versions.fnm}/fnm-linux.zip`;
const archive = resolve(vendor);

// Use only files available in a fresh checkout. A stub is the only curl on PATH.
function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-resources-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const file = path => join(cwd, path);
  for (const path of ["catalog/base.json", "assets/ohmyzsh/sha256", "assets/ohmyzsh/snapshot.tar.gz",
    `assets/fnm/fnm-v${versions.fnm}-source.tar.gz`, vendor]) {
    mkdirSync(dirname(file(path)), { recursive: true });
    copyFileSync(path, file(path));
  }
  writeFileSync(file("curl"), `#!/bin/bash
set -eu
echo "\${!#}" >> calls
[[ "$*" == *"--proto =https --proto-redir =https"* && "$*" == *"--max-time 180"* ]] || exit 90
case "$SCENARIO" in
  blocked) exit 91 ;;
  timeout|retry)
    if [[ $SCENARIO == timeout || ! -f attempted ]]; then
      echo private-fixture > attempted
      echo partial-zip
      echo private-fixture >&2
      exit 28
    fi ;;
  missing) printf 404 >&2; exit 22 ;;
  tls) echo private-fixture >&2; exit 60 ;;
  truncated) echo partial-zip; exit 0 ;;
esac
/bin/cat "$ARCHIVE"
printf 200 >&2
`, { mode: 0o700 });
  const calls = () => existsSync(file("calls")) ? readFileSync(file("calls"), "utf8").trim().split("\n") : [];
  const destination = file("assets/fnm/fnm-linux.zip");
  function run(env = {}, scenario = "blocked", platform = "gitee") {
    const result = spawnSync(process.execPath, [resolve("scripts/ci/setup/resources.mjs"), "--fnm-only"], {
      cwd, encoding: "utf8", timeout: 15000,
      env: { PATH: cwd, ARCHIVE: archive, SCENARIO: scenario, WSLCTL_CI_PLATFORM: platform, ...env },
    });
    assert.ifError(result.error);
    assert.doesNotMatch(result.stdout + result.stderr, /private-fixture|partial-zip|Buffer\(|node:internal|Command failed/);
    assert.ok(!readdirSync(dirname(destination)).some(item => item.startsWith("fnm-linux.zip.")));
    return result;
  }
  return { file, run, calls, destination };
}

test("Gitee restores the pinned fnm archive offline and validates it again without replacing it", (t) => {
  const { run, destination, calls } = fixture(t);
  const first = run();
  assert.equal(first.status, 0, first.stderr);
  assert.match(first.stdout, /Gitee offline archive/);
  assert.match(first.stdout, /Verified fnm .* SHA-256/);
  assert.deepEqual(readFileSync(destination), readFileSync(archive));
  const before = statSync(destination).ino;
  assert.equal(run().status, 0);
  assert.equal(statSync(destination).ino, before);
  truncateSync(destination, 10);
  assert.equal(run().status, 1);
  assert.equal(statSync(destination).size, 10);
  assert.deepEqual(calls(), []);
});

test("Gitee refuses missing, truncated, modified or symlinked offline files without a network fallback", (t) => {
  const { file, run, calls, destination } = fixture(t);
  const original = file(vendor);
  unlinkSync(original);
  assert.match(run().stderr, /Missing or invalid file/);
  writeFileSync(original, "truncated");
  assert.match(run().stderr, /Size mismatch/);
  const bad = readFileSync(archive);
  bad[0] ^= 1;
  writeFileSync(original, bad);
  assert.match(run().stderr, /SHA-256 mismatch/);
  unlinkSync(original);
  symlinkSync(archive, original);
  assert.match(run().stderr, /Missing or invalid file/);
  assert.equal(existsSync(destination), false);
  assert.deepEqual(calls(), []);
});

test("An explicit cache wins over a mirror and cannot silently fall back", (t) => {
  const { file, run, calls, destination } = fixture(t);
  const env = { WSLCTL_FNM_CACHE: file("private-fixture"), WSLCTL_FNM_URL: "https://private-fixture/fnm" };
  assert.equal(run(env).status, 1);
  assert.equal(existsSync(destination), false);
  copyFileSync(archive, env.WSLCTL_FNM_CACHE);
  const cached = run(env);
  assert.equal(cached.status, 0, cached.stderr);
  assert.match(cached.stdout, /configured cache/);
  assert.deepEqual(calls(), []);
});

test("GitHub, CNB and local builds still use the pinned upstream release", (t) => {
  for (const platform of ["github", "cnb", ""]) {
    const { run, calls } = fixture(t);
    const result = run({}, "ok", platform);
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(calls(), [upstream]);
  }
});

test("An explicit Gitee mirror starts with fresh bytes after a timeout", (t) => {
  const { run, calls, destination } = fixture(t);
  const url = "https://private-fixture/fnm";
  const result = run({ WSLCTL_FNM_URL: url }, "retry");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /curl 28/);
  assert.deepEqual(calls(), [url, url]);
  assert.deepEqual(readFileSync(destination), readFileSync(archive));
});

test("Repeated curl timeouts produce a short diagnostic without exposing URLs or partial ZIPs", (t) => {
  const { run, calls, destination } = fixture(t);
  const result = run({ WSLCTL_FNM_URL: "https://private-fixture/fnm" }, "timeout");
  assert.equal(result.status, 1);
  assert.equal(calls().length, 3);
  assert.match(result.stderr, /3\/3 failed \(curl 28\)/);
  assert.equal(existsSync(destination), false);
});

test("Invalid URLs, TLS errors and downloaded integrity failures stop immediately", (t) => {
  const { run, calls, destination } = fixture(t);
  for (const url of ["private-fixture", "http://private-fixture", "https://user:private-fixture@mirror.invalid/",
    "https://mirror.invalid/?private-fixture", "https://mirror.invalid/#private-fixture"]) {
    assert.equal(run({ WSLCTL_FNM_URL: url }).status, 1);
  }
  assert.deepEqual(calls(), []);
  const env = { WSLCTL_FNM_URL: "https://private-fixture/fnm" };
  assert.match(run(env, "missing").stderr, /curl 22, HTTP 404/);
  assert.match(run(env, "tls").stderr, /curl 60/);
  assert.match(run(env, "truncated").stderr, /Size mismatch/);
  assert.equal(calls().length, 3);
  assert.equal(existsSync(destination), false);
});

test("runtime inputs reject altered archives, pin SRI and use domestic mirrors first only on Gitee", async () => {
  const { verifyAsset, urls } = await import("./setup/runtime-resources.mjs");
  const { createHash } = await import("node:crypto");
  const bytes = Buffer.from("test");
  const sri = "sha512-" + createHash("sha512").update(bytes).digest("base64");
  assert.equal(verifyAsset(bytes, sri, 4, "pnpm"), bytes);
  assert.throws(() => verifyAsset(bytes, sri, 5, "pnpm"), /Size/);
  assert.throws(() => verifyAsset(Buffer.from("fake"), sri, 4, "pnpm"), /Integrity/);
  for (const root of ["https://registry.npmjs.org", "https://nodejs.org/dist"]) {
    const paths = urls("gitee", root, "/asset");
    assert.match(paths[0], /npmmirror/);
    assert.equal(paths.at(-1), root + "/asset");
    assert.deepEqual(urls("github", root, "/asset"), [root + "/asset"]);
  }
});

test("runtime inputs retry transport errors and unavailable mirrors but stop on TLS and local failures", async () => {
  const { canRetry } = await import("./setup/runtime-resources.mjs");
  assert.equal(canRetry(28, "200"), true);
  assert.equal(canRetry(22, "404"), true);
  assert.equal(canRetry(22, "503"), true);
  assert.equal(canRetry(22, "401"), false);
  assert.equal(canRetry(60, "000"), false);
  assert.equal(canRetry(23, "200"), false);
});
