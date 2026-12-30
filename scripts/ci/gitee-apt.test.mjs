import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

function run(t, scenario, os = "ubuntu", suite = "jammy") {
  const cwd = mkdtempSync(join(tmpdir(), "wslctl-apt-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  // Never expose the host's apt, sudo or download tools, even if a stub is missing.
  for (const utility of ["bash", "chmod", "cp", "date", "env", "grep", "mkdir", "mktemp", "rm", "sleep", "sort", "stat", "tee"]) {
    symlinkSync("/usr/bin/" + utility, join(cwd, utility));
  }
  const stub = (name, body) => writeFileSync(join(cwd, name), "#!/bin/bash\nset -eu\n" + body, { mode: 0o700 });
  stub("timeout", 'export TIMED=1\nexec /usr/bin/timeout "$@"');
  if (scenario === "transport") {
    stub("apt-helper", `
      [[ $TIMED == 1 && $5 == download-file ]]
      echo "$6" >> "$TMPDIR/transport"
      case "$6" in
        *aliyun*) exit 124 ;;
        *tuna*) echo "HTML error" > "$7" ;;
        *ustc*) sleep 0.02; printf '%s\\n' "Codename: $SUITE" "-----END PGP SIGNATURE-----" > "$7" ;;
      esac
    `);
  }
  stub("curl", `
    echo "$*" >> "$TMPDIR/probes"
    case "$SCENARIO:$*" in
      offline:*|bad:*tuna*) exit 28 ;;
      bad:*ustc*) echo "503 262144 9000000" ;;
      fallback:*ustc*) exit 28 ;;
      fallback:*aliyun*) echo "206 262144 2500000" ;;
      range:*tuna*) echo "206 4096 9900000" ;;
      range:*ustc*) echo "200 1792000 950000" ;;
      *tuna*) echo "206 262144 1800000" ;;
      *ustc*) echo "206 262144 900000" ;;
      *aliyun*) echo "206 262144 23000" ;;
      *) exit 2 ;;
    esac
  `);
  stub("apt-get", `
    for arg; do
      case "$arg" in Dir::Etc::sourcelist=*) list=\${arg#*=} ;; esac
    done
    case "$(<"$list")" in
      *tuna*) site=tuna ;;
      *ustc*) site=ustc ;;
      *aliyun*) site=aliyun ;;
      *) exit 2 ;;
    esac
    case " $* " in
      *" update "*) stage=update ;;
      *" --download-only "*) stage=download ;;
      *" --no-download "*) stage=install ;;
      *) exit 2 ;;
    esac
    echo "$site $stage \${TIMED:-0}" >> "$TMPDIR/steps"
    echo "$*" >> "$TMPDIR/options"
    cp "$list" "$TMPDIR/$site.list"
    case "$SCENARIO:$site:$stage" in
      retry:ustc:update) exit 124 ;;
      signature:*:update) echo "W: GPG error: invalid signature" >&2; exit 100 ;;
      sqv:*:update) echo "E: Sub-process /usr/bin/sqv returned an error code (1)" >&2; exit 100 ;;
      lock:*:download) echo "E: Could not get lock /var/lib/dpkg/lock-frontend" >&2; exit 100 ;;
      corrupt:*:download) echo "E: Hash Sum mismatch" >&2; exit 100 ;;
      retry:tuna:download|offline:*:update|dpkg:*:install) exit 100 ;;
    esac
  `);
  const result = spawnSync("/bin/bash", ["-euo", "pipefail", "-c",
    'admin=(); source "$1"; gitee_apt_install "$2" "$3" curl git', "test", resolve("scripts/ci/setup/gitee-apt.sh"), os, suite], {
    cwd, encoding: "utf8", timeout: 10000, env: { PATH: cwd, TMPDIR: cwd, SCENARIO: scenario, SUITE: suite },
  });
  assert.ifError(result.error);
  const read = (file) => readFileSync(join(cwd, file), "utf8").trim();
  const steps = existsSync(join(cwd, "steps")) ? read("steps").split("\n") : [];
  return { ...result, read, steps };
}

test("Gitee measures APT transport directly and ignores timed-out or malformed indexes", (t) => {
  const { status, stderr, read, steps } = run(t, "transport");
  assert.equal(status, 0, stderr);
  assert.deepEqual(steps, ["ustc update 1", "ustc download 1", "ustc install 0"]);
  const probes = read("transport").split("\n");
  assert.equal(probes.length, 3);
  for (const probe of probes) assert.match(probe, /^https:\/\/mirrors\.[\w.]+\/ubuntu\/dists\/jammy\/InRelease$/);
  assert.match(stderr, /aliyun.com probe: 0 B\/s/);
  assert.match(stderr, /tsinghua.edu.cn probe: 0 B\/s/);
});

test("Gitee prefers reachable USTC even when curl measures a faster mirror and keeps signed security updates", (t) => {
  const { status, stderr, read, steps } = run(t, "fast");
  assert.equal(status, 0, stderr);
  assert.match(stderr, /tsinghua.edu.cn probe: 1800000 B\/s/);
  assert.match(stderr, /ustc.edu.cn probe: 900000 B\/s/);
  assert.deepEqual(steps, ["ustc update 1", "ustc download 1", "ustc install 0"]);
  const probes = read("probes").split("\n");
  assert.equal(probes.length, 3);
  for (const probe of probes) {
    assert.match(probe, /--max-time 10\b/);
    assert.match(probe, /--range 0-262143\b/);
    assert.match(probe, /https:\/\/mirrors\.[\w.]+\/ubuntu\/dists\/jammy\/main\/binary-amd64\/Packages\.xz/);
  }
  const list = read("ustc.list");
  assert.match(list, /signed-by=\/usr\/share\/keyrings\/ubuntu-archive-keyring\.gpg/);
  for (const suite of ["jammy", "jammy-updates", "jammy-security"]) {
    assert.ok(list.includes("https://mirrors.ustc.edu.cn/ubuntu " + suite + " "));
  }
  for (const options of read("options").split("\n")) {
    assert.match(options, /Dir::Etc::sourceparts=-/);
    assert.ok(options.includes("Dir::State::lists="));
    assert.doesNotMatch(options + list, /allow-unauthenticated|trusted=yes|allowinsecure.*=true/i);
  }
  assert.match(read("options"), /APT::Update::Error-Mode=any/);
});

test("Gitee uses the faster fallback when the USTC probe times out", (t) => {
  const { status, steps, stderr } = run(t, "fallback");
  assert.equal(status, 0, stderr);
  assert.equal(steps[0], "aliyun update 1");
});

test("Debian probes its own distribution and uses signed main, updates and security repositories", (t) => {
  for (const [suite, scenario] of [["bookworm", "transport"], ["trixie", "fast"]]) {
    const { status, stderr, steps, read } = run(t, scenario, "debian", suite);
    assert.equal(status, 0, stderr);
    assert.deepEqual(steps, ["ustc update 1", "ustc download 1", "ustc install 0"]);
    const transport = scenario === "transport";
    const probes = read(transport ? "transport" : "probes").split("\n");
    const index = transport ? "InRelease" : "main/binary-amd64/Packages.xz";
    assert.equal(probes.length, 3);
    for (const probe of probes) assert.ok(probe.endsWith("/debian/dists/" + suite + "/" + index));
    const entry = "deb [arch=amd64 signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] https://mirrors.ustc.edu.cn";
    assert.deepEqual(read("ustc.list").split("\n"), [
      entry + "/debian " + suite + " main",
      entry + "/debian " + suite + "-updates main",
      entry + "/debian-security " + suite + "-security main",
    ]);
    assert.match(read("options"), /--no-install-recommends curl git/);
  }
});

test("Gitee rejects unsupported distributions and unsafe suites before contacting mirrors", (t) => {
  for (const [os, suite] of [["other", "jammy"], ["ubuntu", ""], ["debian", "../trixie"]]) {
    const { status, stderr, steps, read } = run(t, "fast", os, suite);
    assert.equal(status, 1);
    assert.match(stderr, /Unsupported APT distribution|Invalid APT suite/);
    assert.deepEqual(steps, []);
    assert.throws(() => read("probes"), { code: "ENOENT" });
  }
});

test("Debian retries a timed-out mirror but stops on a failed signature check", (t) => {
  const retry = run(t, "retry", "debian", "bookworm");
  assert.equal(retry.status, 0, retry.stderr);
  assert.deepEqual(retry.steps, ["ustc update 1", "tuna update 1", "tuna download 1",
    "aliyun update 1", "aliyun download 1", "aliyun install 0"]);
  assert.match(retry.read("aliyun.list"), /mirrors\.aliyun\.com\/debian-security bookworm-security main/);
  const failure = run(t, "sqv", "debian", "trixie");
  assert.equal(failure.status, 1);
  assert.deepEqual(failure.steps, ["ustc update 1"]);
  assert.match(failure.stderr, /verification and database locks/);
});

test("Gitee ignores a disconnected mirror and a fast error page", (t) => {
  const { status, steps, stderr } = run(t, "bad");
  assert.equal(status, 0, stderr);
  assert.equal(steps[0], "aliyun update 1");
});

test("Gitee accepts a full index ahead of a truncated range response", (t) => {
  const { status, steps, stderr } = run(t, "range");
  assert.equal(status, 0, stderr);
  assert.equal(steps[0], "ustc update 1");
});

test("Gitee switches mirrors on a timed-out update and a failed package download", (t) => {
  const { status, steps, stderr, read } = run(t, "retry");
  assert.equal(status, 0, stderr);
  assert.deepEqual(steps, ["ustc update 1", "tuna update 1", "tuna download 1",
    "aliyun update 1", "aliyun download 1", "aliyun install 0"]);
  assert.equal(new Set(read("options").match(/Dir::State::lists=\S+/g)).size, 3);
  assert.match(stderr, /update failed .*124/);
  assert.match(stderr, /download failed .*100/);
});

test("Gitee stops before installation if all mirrors fail", (t) => {
  const { status, steps } = run(t, "offline");
  assert.notEqual(status, 0);
  assert.deepEqual(steps, ["ustc update 1", "tuna update 1", "aliyun update 1"]);
});

test("Gitee stops on APT verification failures and package database locks", (t) => {
  for (const scenario of ["signature", "lock", "corrupt"]) {
    const { status, steps, stderr } = run(t, scenario);
    assert.equal(status, 1, stderr);
    assert.deepEqual(steps, scenario === "signature" ? ["ustc update 1"] : ["ustc update 1", "ustc download 1"]);
    assert.match(stderr, /verification and database locks/);
  }
});

test("Gitee never retries or kills an installation after dpkg starts", (t) => {
  const { status, steps } = run(t, "dpkg");
  assert.notEqual(status, 0);
  assert.deepEqual(steps, ["ustc update 1", "ustc download 1", "ustc install 0"]);
});
