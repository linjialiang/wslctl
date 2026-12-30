import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { versionOf } from "./package/files.mjs";

const history = "crates/engine/src/compatible-releases.txt";
const versionFiles = ["Cargo.toml", "Cargo.lock", history];

// Run real Git hooks in a disposable repository, with no remotes or personal hooks.
function fixture(t, version = "0.1.0-rc.9") {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-version-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const run = (command, ...args) => {
    const result = spawnSync(command, args, {
      cwd, encoding: "utf8", env: { PATH: process.env.PATH, HOME: cwd, GIT_CONFIG_NOSYSTEM: "1" },
    });
    if (result.status !== 0) throw Error(result.stderr + result.stdout);
    return result.stdout.trim();
  };
  const git = (...args) => run("git", ...args);
  const write = (path, text) => {
    mkdirSync(dirname(join(cwd, path)), { recursive: true });
    writeFileSync(join(cwd, path), text);
  };
  const read = (path) => readFileSync(join(cwd, path), "utf8");
  const commit = () => git("commit", "-qm", "fixture");
  const prepare = (mode) => run("bash", "scripts/release-version.sh", mode);
  function check(expected) {
    assert.equal(versionOf(git("show", "HEAD:Cargo.toml")), expected);
    const lock = git("show", "HEAD:Cargo.lock");
    const versions = [...lock.matchAll(/^name = "wslctl-.*"\nversion = "([^"]+)"/gm)];
    assert.deepEqual(versions.map((entry) => entry[1]), Array(8).fill(expected));
    assert.ok(lock.includes('name = "external"\nversion = "0.1.0-rc.9"'));
    assert.equal(git("status", "--porcelain", "--", ...versionFiles), "");
  }
  git("init", "-q");
  git("symbolic-ref", "HEAD", "refs/heads/main");
  git("config", "user.name", "Test");
  git("config", "user.email", "test@example.invalid");
  for (const path of [".githooks", "scripts/release-version.sh"]) {
    cpSync(path, join(cwd, path), { recursive: true });
  }
  write(history, "0.1.0-rc.2\n");
  write("Cargo.toml", '[workspace.package]\nversion = "' + version + '"\n');
  const packages = Array.from({ length: 8 }, (_, i) =>
    '[[package]]\nname = "wslctl-' + i + '"\nversion = "' + version + '"\n');
  write("Cargo.lock", packages.join("") + '[[package]]\nname = "external"\nversion = "0.1.0-rc.9"\n');
  git("config", "core.hooksPath", ".githooks");
  git("add", ".");
  commit();
  return { git, read, write, commit, prepare, check };
}

test("staged product changes bump an RC once, ignoring docs, tests and unstaged edits", (t) => {
  const { git, read, write, commit, check } = fixture(t);
  write("README.md", "docs");
  write(".gitignore", "*.tmp");
  write("crates/engine/tests/test.rs", "test");
  write("scripts/ci/version.test.mjs", "test");
  write("scripts/ci/setup/mirrors.test.mjs", "test");
  write("scripts/ci/README.md", "docs");
  git("add", ".");
  write("crates/engine/src/lib.rs", "product");
  commit();
  check("0.1.0-rc.9");
  git("add", "crates");
  write("README.md", "unstaged");
  commit();
  check("0.1.0-rc.10");
  assert.equal(git("show", "HEAD:README.md"), "docs");
  assert.equal(read(history), "0.1.0-rc.2\n0.1.0-rc.9\n");
  git("mv", "crates/engine/src/lib.rs", "old.txt");
  commit();
  check("0.1.0-rc.11");
});

test("each release workflow and shared build input triggers a single RC increment", (t) => {
  const { git, write, commit, prepare, check } = fixture(t);
  let number = 9;
  for (const paths of [
    [".workflow/release.yml", "scripts/ci/setup/gitee-apt.sh", "docs/ci/gitee.md"],
    [".github/workflows/release.yml"],
    [".cnb.yml"],
    [".workflow/validate.yml"],
    ["scripts/ci/build/pipeline.sh"],
    ["scripts/ci/vendor/fnm.zip"],
    ["scripts/ci/publish/release.mjs", "crates/engine/src/lib.rs"],
  ]) {
    for (const path of paths) write(path, "change");
    git("add", ".");
    prepare("--staged");
    commit();
    check(`0.1.0-rc.${++number}`);
  }
});

test("manual RC and stable promotion are explicit, repeatable and do not double bump", (t) => {
  const { git, read, write, commit, prepare, check } = fixture(t);
  for (const [action, version] of [["rc", "0.1.0-rc.10"], ["stable", "0.1.0"]]) {
    prepare(action);
    assert.equal(git("diff", "--cached", "--name-only"), "");
    git("add", ...versionFiles);
    prepare("--staged");
    commit();
    check(version);
  }
  assert.equal(read(history), "0.1.0-rc.2\n0.1.0-rc.9\n0.1.0-rc.10\n");
  write("crates/engine/src/lib.rs", "change");
  git("add", ".");
  commit();
  check("0.1.0");
  assert.throws(() => prepare("stable"), /existing release candidate/);
});

test("reject partial version edits, inconsistent locks and reused tags without changing files", (t) => {
  const { git, read, write, commit } = fixture(t);
  write("crates/engine/src/lib.rs", "change");
  git("add", ".");
  const manifest = read("Cargo.toml");
  write("Cargo.toml", manifest + "# work in progress\n");
  assert.throws(commit, /Unstaged version files/);
  assert.equal(read("Cargo.toml"), manifest + "# work in progress\n");
  write("Cargo.toml", manifest);
  const lock = read("Cargo.lock");
  write("Cargo.lock", lock.replace("0.1.0-rc.9", "0.1.0-rc.4"));
  git("add", "Cargo.lock");
  assert.throws(commit, /eight wslctl packages/);
  write("Cargo.lock", lock);
  git("add", "Cargo.lock");
  git("tag", "v0.1.0-rc.10");
  assert.throws(commit, /already exists/);
  assert.equal(read("Cargo.toml"), manifest);
  assert.equal(read(history), "0.1.0-rc.2\n");
});

test("a local merge of two branches that chose the same candidate advances it once", (t) => {
  const { git, write, commit, check } = fixture(t);
  git("switch", "-qc", "topic");
  write("crates/engine/src/lib.rs", "product");
  git("add", ".");
  commit();
  check("0.1.0-rc.10");
  git("switch", "-q", "main");
  write("rust-toolchain.toml", "toolchain");
  git("add", ".");
  commit();
  check("0.1.0-rc.10");
  assert.throws(() => git("merge", "--no-edit", "topic"), /Updated the merge version/);
  commit();
  check("0.1.0-rc.11");
});

test("path-limited commits and RC downgrades cannot unexpectedly rewrite the index", (t) => {
  const { git, read, write, commit, check } = fixture(t);
  write("crates/engine/src/lib.rs", "product");
  git("add", "crates");
  assert.throws(() => git("commit", "-qm", "partial", "--", "crates"), /without path arguments/);
  check("0.1.0-rc.9");
  write("Cargo.toml", read("Cargo.toml").replace("rc.9", "rc.8"));
  git("add", "Cargo.toml");
  assert.throws(commit, /RC numbers must increase/);
  assert.equal(read(history), "0.1.0-rc.2\n");
});

test("alpha and beta versions are not promoted by product commits", (t) => {
  for (const version of ["0.2.0-alpha.1", "0.2.0-beta.1"]) {
    const { git, write, commit, check } = fixture(t, version);
    write("rust-toolchain.toml", "toolchain");
    git("add", ".");
    commit();
    check(version);
  }
});
