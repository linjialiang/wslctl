import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import { test } from "node:test";
import { checkGiteeOrigin, executables, mainPush, repository, sums, verifyExe, versionOf } from "./package/files.mjs";
import { client } from "./publish/clients.mjs";
import { giteeHint } from "./publish/operations.mjs";
import { publish } from "./publish/release.mjs";

test("workspace version supports the four release channels", () => {
  for (const version of ["0.1.0", "0.1.0-alpha.1", "0.1.0-beta.2", "0.1.0-rc.3"]) {
    assert.equal(versionOf(`[workspace.package]\nversion = "${version}"`), version);
  }
  assert.throws(() => versionOf('[workspace.package]\nversion = "../other"'));
  assert.throws(() => client("gitea", {}));
  assert.throws(() => client("github", { GITHUB_SERVER_URL: "https://example.org" }));
});

test("release PE verification checks subsystem, architecture and embedded binary", () => {
  assert.deepEqual(executables, ["wslctl.exe", "wslctl-cli.exe", "wslctl-offline.exe"]);
  const agent = Buffer.from("static-agent");
  const data = Buffer.alloc(256);
  data.write("MZ");
  data.writeUInt32LE(64, 60);
  data.write("PE", 64);
  data.writeUInt16LE(0x8664, 68);
  data.writeUInt16LE(0x20b, 88);
  data.writeUInt16LE(2, 156);
  assert.throws(() => verifyExe(data, executables[0], agent), /missing/);
  agent.copy(data, 200);
  verifyExe(data, executables[0], agent);
  verifyExe(data, executables[2], agent);
  assert.throws(() => verifyExe(data, executables[1], agent), /subsystem/);
  data.writeUInt16LE(3, 156);
  verifyExe(data, executables[1], agent);
  data.writeUInt16LE(0xaa64, 68);
  assert.throws(() => verifyExe(data, executables[1], agent), /Wrong/);
});

const info = { tag: "v0.1.0-beta.2", commit: "b".repeat(40) };
const later = { ...info, commit: "c".repeat(40) };
const files = releaseFiles(info.tag);

function releaseFiles(tag) {
  const files = new Map([...executables, "README.md"]
    .map((name) => [name, Buffer.from(name)]));
  files.set("SHA256SUMS", Buffer.from(sums(files)));
  return files;
}

function testReleaseChannels(description, exercise) {
  for (const [tag, prerelease] of [["v0.1.0-rc.3", true], ["v0.1.0", false]]) {
    test(`${description} (${tag})`, (t) => exercise(t, {
      info: { ...info, tag }, later: { ...later, tag }, files: releaseFiles(tag), prerelease,
    }));
  }
}

test("only main push events supply release commits, even if a PR targets main", () => {
  const github = { GITHUB_SHA: info.commit, GITHUB_SERVER_URL: "https://github.com",
    GITHUB_REF: "refs/heads/main", GITHUB_EVENT_NAME: "push" };
  const gitee = { GITEE_BRANCH: "main", GITEE_COMMIT: info.commit };
  const cnb = { CNB_EVENT: "push", CNB_BRANCH: "main", CNB_COMMIT: info.commit };
  for (const [platform, env, invalid] of [
    ["github", github, [{ GITHUB_EVENT_NAME: "pull_request" }, { GITHUB_EVENT_NAME: "workflow_dispatch" },
      { GITHUB_SERVER_URL: "https://gitea.example.org" }, { GITHUB_REF: "refs/tags/v0.1.0" }]],
    ["gitee", gitee, [{ GITEE_BRANCH: "feature/test" }, { GITEE_PULL_ID: "23" },
      { GITEE_SOURCE_BRANCH: "main" }, { GITEE_SOURCE_COMMIT: info.commit }, { GITEE_TAG: info.tag }]],
    ["cnb", cnb, [{ CNB_EVENT: "pull_request" }, { CNB_EVENT: "tag_push" },
      { CNB_BRANCH: "other" }, { CNB_COMMIT: "1234" }]],
  ]) {
    assert.equal(mainPush(platform, env), info.commit);
    for (const override of invalid) assert.throws(() => mainPush(platform, { ...env, ...override }));
  }
  assert.throws(() => client("gitee", { WSLCTL_GITEE_REPO: "a/repo",
    GITEE_REPO: "another/repo", WSLCTL_GITEE_TOKEN: "fixture" }));
});

test("Gitee checks the repository owner and path independently of the display name", () => {
  const repo = repository("gitee", { GITEE_REPO: "wslctl（WSL 管家）", WSLCTL_GITEE_REPO: "owner/wslctl" });
  for (const origin of ["https://user:fixture@gitee.com/owner/wslctl.git", "https://gitee.com/owner/wslctl/",
    "git@gitee.com:owner/wslctl.git", "ssh://git@gitee.com:22/owner/wslctl.git"]) {
    checkGiteeOrigin(repo, origin);
  }
  for (const origin of ["https://user:fixture@gitee.com/other/wslctl.git", "https://gitee.com/owner/other.git",
    "git@other.example:owner/wslctl.git", "https://gitee.com.example/owner/wslctl.git", "fixture@bad-url"]) {
    assert.throws(() => checkGiteeOrigin(repo, origin), (error) => !error.message.includes("fixture"));
  }
});

testReleaseChannels("GitHub publishes a verified draft once and never overwrites attachments", async (t, {
  info, later, files, prerelease,
}) => {
  const remote = client("github", { GH_TOKEN: "fixture", GITHUB_REPOSITORY: "org/repo",
    GITHUB_SERVER_URL: "https://github.com" });
  const releases = [];
  let ref;
  t.mock.method(globalThis, "fetch", async (url, options) => {
    assert.equal(url.host, "api.github.com");
    assert.equal(options.headers.Authorization, "Bearer fixture");
    const base = "/repos/org/repo";
    if (url.pathname === `${base}/branches/main`) return Response.json({ commit: { sha: info.commit } });
    if (url.pathname === `${base}/git/ref/tags/${info.tag}`) {
      return ref ? Response.json(ref) : new Response(null, { status: 404 });
    }
    assert.equal(url.pathname, `${base}/git/refs`);
    assert.equal(options.method, "POST");
    assert.equal(ref, undefined);
    const body = JSON.parse(options.body);
    assert.deepEqual(body, { ref: `refs/tags/${info.tag}`, sha: info.commit });
    ref = { ref: body.ref, object: { type: "commit", sha: body.sha } };
    return Response.json(ref, { status: 201 });
  });
  const commands = t.mock.method(childProcess, "execFileSync", (program, args, options) => {
    assert.equal(program, "gh");
    assert.equal(options.env.GH_REPO, "org/repo");
    assert(!args.includes("fixture"));
    if (args[0] === "api") {
      return Buffer.from(args.includes("--slurp") ? JSON.stringify([releases]) : info.commit);
    }
    assert.equal(args[2], info.tag);
    const [release] = releases;
    switch (args[1]) {
      case "create":
        assert.equal(ref.object.sha, info.commit);
        assert(args.includes("--verify-tag") && args.includes("--draft"));
        assert.equal(args.includes("--prerelease"), prerelease);
        releases.push({ id: 1, tag_name: info.tag, draft: true, prerelease,
          body: args[args.indexOf("--notes") + 1], assets: [] });
        break;
      case "upload":
        assert(release.draft && !args.includes("--clobber"));
        release.assets.push({ name: args[3].slice("dist/".length) });
        break;
      case "download":
        return files.get(args[args.indexOf("--pattern") + 1]);
      case "edit":
        assert(release.draft && args.includes("--draft=false"));
        assert.equal(release.assets.length, files.size);
        release.draft = false;
        break;
      default:
        throw new Error("Unexpected GitHub CLI call");
    }
  });
  syncBuiltinESMExports();
  try {
    assert.equal(await publish(remote, info, files), "published");
    const log = t.mock.method(console, "log", () => {});
    assert.equal(await publish(remote, info, files), "skipped");
    assert.equal(log.mock.calls.some(({ arguments: [line] }) => line.includes("core.hooksPath")), false);
    assert.equal(await publish(remote, later, files), "skipped");
    assert.equal(log.mock.calls.some(({ arguments: [line] }) => line.includes("core.hooksPath")), prerelease);
    assert.equal(releases.length, 1);
    assert.equal(releases[0].draft, false);
    assert.deepEqual(releases[0].assets.map((asset) => asset.name), [...files.keys()]);
  } finally {
    commands.mock.restore();
    syncBuiltinESMExports();
  }
});

test("partial publication retries missing files only and detects conflicts before writing", async () => {
  const uploaded = [];
  let release;
  const remote = {
    tagCommit: () => info.commit,
    find: () => release,
    create(fields) {
      assert.equal(fields.prerelease, true);
      release = { ...fields, id: 1, assets: [] };
      return release;
    },
    upload(_release, name, bytes) {
      uploaded.push(name);
      release.assets.push({ name, bytes });
      if (uploaded.length === 1) throw Object.assign(new Error("Acknowledgement lost"), { code: "ECONNRESET" });
    },
    download: (_release, asset) => asset.bytes,
  };
  await publish(remote, info, files);
  assert.deepEqual(uploaded, [...files.keys()]);
  await publish(remote, info, files);
  assert.equal(uploaded.length, files.size);
  release.assets.shift();
  await assert.rejects(publish(remote, later, files), /Remote tag mismatch/);
  const rebuilt = new Map(files).set("SHA256SUMS", Buffer.from("another build"));
  await assert.rejects(publish(remote, info, rebuilt), /checksum manifest/);
  release.assets[0].bytes = Buffer.from("different");
  await assert.rejects(publish(remote, info, files), /conflicting/);
  assert.equal(uploaded.length, files.size);
  release.assets[0].bytes = files.get(release.assets[0].name);
  await publish(remote, info, files);
  assert.deepEqual(uploaded.slice(files.size), [executables[0]]);
  remote.tagCommit = () => undefined;
  await assert.rejects(publish(remote, info, files), /Unexpected release identity/);
});

const cnbAccept = "application/vnd.cnb.api+json";

for (const platform of ["gitee", "cnb"]) {
  testReleaseChannels(`${platform} verifies the upstream tag, uploads and re-downloads the exact bytes`, async (t, {
    info, later, files, prerelease,
  }) => {
    const env = { GITEE_REPO: "project", WSLCTL_GITEE_REPO: "owner/project", WSLCTL_GITEE_TOKEN: "fixture",
      CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" };
    const remote = client(platform, env);
    let release, tag;
    let pendingTagReads = 0;
    if (platform === "gitee") {
      t.mock.method(globalThis, "setTimeout", (resolve) => queueMicrotask(resolve));
    }
    const assets = [];
    const bytes = new Map();
    const uploads = [];
    t.mock.method(globalThis, "fetch", async (input, options) => {
      const url = new URL(input);
      const path = decodeURIComponent(url.pathname);
      const headers = new Headers(options.headers);
      if (url.hostname === "cache.example.org") {
        assert.equal(headers.has("Authorization"), false);
        assert.notEqual(headers.get("Accept"), cnbAccept);
        if (options.method === "PUT") {
          uploads.push(path.slice(1));
          bytes.set(path.slice(1), options.body);
          return new Response(null);
        }
        return new Response(bytes.get(path.slice(1)));
      }
      assert.equal(headers.get("Authorization"), "Bearer fixture");
      if (platform === "cnb") {
        assert.equal(url.origin, "https://api.cnb.cool");
        assert(path.startsWith("/org/repo/-/"));
        assert.equal(headers.get("Accept"), cnbAccept);
        if (options.body) assert.equal(headers.get("Content-Type"), "application/json");
      } else {
        assert.equal(url.origin, "https://gitee.com");
        assert(path.startsWith("/api/v5/repos/owner/project/"));
        assert(!url.searchParams.has("access_token"));
        assert.notEqual(headers.get("Accept"), cnbAccept);
        if (options.method === "POST" && !path.endsWith("/attach_files")) {
          assert.equal(headers.get("Content-Type"), "application/json");
          assert(!options.body.includes("fixture"));
        }
      }
      if (path.endsWith("/branches/main")) return Response.json({ commit: { sha: info.commit } });
      if (path.endsWith("/tags")) {
        if (options.method === "GET") {
          if (tag && ++pendingTagReads <= 2) return Response.json([]);
          return Response.json(tag ? [tag] : []);
        }
        assert.equal(options.method, "POST");
        assert.equal(tag, undefined);
        if (platform === "gitee") {
          assert.deepEqual(JSON.parse(options.body), { tag_name: info.tag, refs: info.commit });
          tag = { name: info.tag, commit: { sha: info.commit } };
          return new Response("Created", { status: 201 });
        } else {
          assert.deepEqual(JSON.parse(options.body), { name: info.tag, target: info.commit });
          tag = { name: info.tag, target_type: "commit", target: info.commit };
        }
        return Response.json(tag, { status: 201 });
      }
      if (path.includes("/git/tags/")) return tag ? Response.json(tag) : new Response(null, { status: 404 });
      if (path.includes("/releases/tags/")) {
        if (release) return Response.json({ ...release, assets });
        return platform === "gitee" ? Response.json(null) : new Response(null, { status: 404 });
      }
      if (path.endsWith("/releases")) {
        if (platform === "gitee") assert.equal(pendingTagReads, 3);
        assert.equal(tag.name, info.tag);
        assert.equal(release, undefined);
        const body = JSON.parse(options.body);
        assert.equal(body.target_commitish, info.commit);
        assert.equal(body.tag_name, info.tag);
        assert.equal(body.prerelease, prerelease);
        release = { ...body, id: platform === "cnb" ? "9007199254740993" : 7 };
        return Response.json(release, { status: 201 });
      }
      if (path.endsWith("attach_files")) {
        assert(path.endsWith(`/releases/${release.id}/attach_files`));
        if (options.method !== "POST") return Response.json(assets);
        const wire = new Request(url, options);
        assert.match(wire.headers.get("Content-Type"), /^multipart\/form-data; boundary=/);
        assert.deepEqual([...options.body.keys()], ["file"]);
        const file = options.body.get("file");
        uploads.push(file.name);
        bytes.set(file.name, Buffer.from(await file.arrayBuffer()));
        const asset = { name: file.name, id: assets.length + 1 };
        assets.push(asset);
        return new Response("Created", { status: 201 });
      }
      if (path.endsWith("asset-upload-url")) {
        assert.equal(options.method, "POST");
        assert.equal(path, `/org/repo/-/releases/${release.id}/asset-upload-url`);
        const body = JSON.parse(options.body);
        assert.equal(body.overwrite, false);
        assert.equal(body.ttl, 0);
        assert.equal(body.size, files.get(body.asset_name).length);
        const confirm = `https://api.cnb.cool/org/repo/-/releases/${release.id}/asset-upload-confirmation`;
        return Response.json({ upload_url: `https://cache.example.org/${body.asset_name}?signature=fixture`,
          verify_url: `${confirm}/fixture/${body.asset_name}?ttl=0` }, { status: 201 });
      }
      if (path.startsWith(`/org/repo/-/releases/${release.id}/asset-upload-confirmation/fixture/`)) {
        assert.equal(options.method, "POST");
        assert.equal(url.searchParams.get("ttl"), "0");
        const name = path.split("/").at(-1);
        assert.deepEqual(bytes.get(name), files.get(name));
        assets.push({ name });
        return new Response(assets.length === 1 ? null : "OK", { status: 200 });
      }
      if (path.includes(`/releases/download/${info.tag}/`)) {
        return Response.redirect(`https://cache.example.org/${path.split("/").at(-1)}`, 302);
      }
      if (path.endsWith("/download")) {
        const asset = assets.find((item) => item.id === Number(path.split("/").at(-2)));
        assert(path.endsWith(`/releases/${release.id}/attach_files/${asset.id}/download`));
        return Response.redirect(`https://cache.example.org/${asset.name}`, 302);
      }
      throw new Error(`Unexpected endpoint ${path}`);
    });
    assert.equal(await publish(remote, info, files), "published");
    assert.deepEqual(bytes, files);
    assert.equal(await publish(remote, later, files), "skipped");
    assert.equal(assets.length, files.size);
    assert.deepEqual(uploads, [...files.keys()]);
  });
}

test("CNB stops on HTTP 406 without retrying or treating the tag as missing", async (t) => {
  const remote = client("cnb", { CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" });
  const requests = [];
  t.mock.method(globalThis, "fetch", (url, options) => {
    requests.push([options.method, url.pathname]);
    assert.equal(new Headers(options.headers).get("Accept"), cnbAccept);
    return new Response(null, { status: 406 });
  });
  await assert.rejects(publish(remote, info, files), /HTTP 406/);
  assert.deepEqual(requests, [["GET", `/org/repo/-/git/tags/${info.tag}`]]);
});

test("an empty success response cannot authorize a new tag", async (t) => {
  const remote = client("cnb", { CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" });
  const fetch = t.mock.method(globalThis, "fetch", () => new Response(null, { status: 200 }));
  await assert.rejects(publish(remote, info, files), /Read tag failed/);
  assert.equal(fetch.mock.callCount(), 1);
});

test("stale builds, denied writes, competing commits and missing tag readback cannot create a release", async () => {
  let tagWrites = 0;
  const remote = {
    tagCommit: () => undefined,
    find: () => undefined,
    mainCommit: () => later.commit,
    createTag() { tagWrites++; throw Object.assign(new Error("HTTP 403"), { status: 403 }); },
    create: () => assert.fail("unexpected release"),
  };
  await assert.rejects(publish(remote, info, files), /Remote main has moved/);
  assert.equal(tagWrites, 0);
  remote.mainCommit = () => info.commit;
  await assert.rejects(publish(remote, info, files), /HTTP 403/);
  assert.equal(tagWrites, 1);
  remote.createTag = () => {};
  await assert.rejects(publish(remote, info, files), /mismatch after creation/);
  remote.createTag = () => {
    remote.tagCommit = () => later.commit;
    throw Object.assign(new Error("concurrent creation"), { status: 409 });
  };
  await assert.rejects(publish(remote, info, files), /mismatch after creation/);
  await assert.rejects(publish(remote, info, files), /Remote tag mismatch/);
});

test("concurrent creation of the same tag can finish its stable release, never a moved tag", async () => {
  const stable = { ...info, tag: "v0.1.0" };
  const files = releaseFiles(stable.tag);
  let release, published = false;
  const remote = {
    tagCommit: () => undefined,
    find: () => release,
    mainCommit: () => info.commit,
    createTag() {
      remote.tagCommit = () => info.commit;
      throw Object.assign(new Error("ref already exists"), { status: 422 });
    },
    create(fields) {
      assert.equal(fields.prerelease, false);
      release = { ...fields, id: 1, draft: true, assets: [] };
      return release;
    },
    upload(_release, name, bytes) {
      release.assets.push({ name, bytes });
      if (name === "SHA256SUMS") remote.tagCommit = () => later.commit;
    },
    download: (_release, asset) => asset.bytes,
    finish() { published = true; release.draft = false; },
  };
  await assert.rejects(publish(remote, stable, files), /Tag changed during upload/);
  assert.equal(published, false);
  remote.tagCommit = () => info.commit;
  assert.equal(await publish(remote, stable, files), "published");
  assert.equal(published, true);
  assert.equal(release.assets.length, files.size);
  const original = release.assets[0].bytes;
  release.assets[0].bytes = Buffer.from("broken executable");
  await assert.rejects(publish(remote, { ...stable, commit: later.commit }, files), /checksum manifest/);
  release.assets[0].bytes = original;
  release.assets.at(-1).bytes = Buffer.from("bad checksums");
  await assert.rejects(publish(remote, stable, files), /checksum manifest/);
});

test("a denied upload stops immediately and leaves the original tag available for recovery", async () => {
  let release;
  const attempts = [];
  const remote = {
    tagCommit: () => info.commit,
    find: () => release,
    create(fields) {
      release = { ...fields, id: 1, assets: [] };
      return release;
    },
    upload(_release, name) {
      attempts.push(name);
      throw Object.assign(new Error("HTTP 403"), { status: 403 });
    },
  };
  await assert.rejects(publish(remote, info, files), /HTTP 403/);
  assert.deepEqual(attempts, [executables[0]]);
  await assert.rejects(publish(remote, later, files), /Remote tag mismatch/);
  assert.equal(release.assets.length, 0);
});

test("GitHub peels annotated tags and never treats permission errors as a missing ref", async (t) => {
  const remote = client("github", { GH_TOKEN: "fixture", GITHUB_REPOSITORY: "org/repo",
    GITHUB_SERVER_URL: "https://github.com" });
  const ref = `refs/tags/${info.tag}`;
  let denied = false;
  t.mock.method(globalThis, "fetch", (url, options) => {
    assert.equal(options.method, "GET");
    if (denied) return new Response(null, { status: 403 });
    if (url.pathname.endsWith(`/git/ref/tags/${info.tag}`)) {
      return Response.json({ ref, object: { type: "tag", sha: later.commit } });
    }
    assert(url.pathname.endsWith(`/git/tags/${later.commit}`));
    return Response.json({ object: { type: "commit", sha: info.commit } });
  });
  assert.equal(await remote.tagCommit(info.tag), info.commit);
  denied = true;
  await assert.rejects(publish(remote, info, files), /HTTP 403/);
});

test("Gitee checks all tag pages before treating a version as new", async (t) => {
  const remote = client("gitee", { GITEE_REPO: "a/b", WSLCTL_GITEE_REPO: "a/b", WSLCTL_GITEE_TOKEN: "fixture" });
  t.mock.method(globalThis, "fetch", (url, options) => {
    assert.equal(options.method, "GET");
    return Response.json(url.searchParams.get("page") === "1"
      ? Array(100).fill({ name: "other" }) : [{ name: info.tag, commit: info.commit }]);
  });
  assert.equal(await remote.tagCommit(info.tag), info.commit);
});

const giteeEnv = { GITEE_REPO: "a/b", WSLCTL_GITEE_REPO: "a/b", WSLCTL_GITEE_TOKEN: "fixture" };

test("Gitee stops on a repeated full listing page before any write", async (t) => {
  const remote = client("gitee", giteeEnv);
  const page = Array.from({ length: 100 }, (_, i) => ({ name: `other-${i}` }));
  const requests = [];
  t.mock.method(globalThis, "fetch", (url, options) => {
    requests.push([options.method, url.searchParams.get("page")]);
    assert(requests.length <= 2);
    return Response.json(page);
  });
  await assert.rejects(publish(remote, info, files), /Read tag failed/);
  assert.deepEqual(requests, [["GET", "1"], ["GET", "2"]]);
});

test("Gitee never replays a tag write or accepts a conflicting or invisible tag", async (t) => {
  const remote = client("gitee", giteeEnv);
  const waits = [];
  t.mock.method(globalThis, "setTimeout", (resolve, ms) => {
    waits.push(ms);
    queueMicrotask(resolve);
  });
  let status, winner, reads, writes;
  t.mock.method(globalThis, "fetch", (url, options) => {
    if (options.method === "POST") {
      writes++;
      assert(url.pathname.endsWith("/tags"));
      return new Response("sensitive provider details", { status });
    }
    if (url.pathname.endsWith("/branches/main")) return Response.json({ commit: info.commit });
    if (url.pathname.endsWith("/tags")) {
      if (!writes || ++reads === 1 || !winner) return Response.json([]);
      return Response.json([{ name: info.tag, commit: winner }]);
    }
    if (winner === info.commit && writes) {
      return new Response("sensitive provider details", { status: 403 });
    }
    return new Response(null, { status: 404 });
  });
  for (const [code, sha, expected, delays] of [
    [201, undefined, /tag not visible/, [1000, 2000]],
    [201, later.commit, /mismatch after creation/, [1000]],
    [409, later.commit, /mismatch after creation/, [1000]],
    [422, undefined, /Create tag failed \(HTTP 422\)/, [1000, 2000]],
    [409, info.commit, /Read release failed \(HTTP 403\)/, [1000]],
    [401, undefined, /Create tag failed \(HTTP 401\)/, []],
    [403, undefined, /Create tag failed \(HTTP 403\)/, []],
    [415, undefined, /Create tag failed \(HTTP 415\)/, []],
    [503, undefined, /Create tag failed \(HTTP 503\)/, []],
  ]) {
    status = code;
    winner = sha;
    reads = writes = 0;
    await assert.rejects(publish(remote, info, files), (error) => {
      assert.match(error.message, expected);
      const hint = giteeHint(error);
      if ([401, 403, 415, 422].includes(error.cause?.status)) assert(hint.length > 0);
      assert.doesNotMatch(error.message + hint, /sensitive|fixture/);
      return true;
    });
    assert.equal(writes, 1);
    assert.deepEqual(waits.splice(0), delays);
  }
});

test("Gitee validates release and paginated attachment metadata before adding files", async (t) => {
  const remote = client("gitee", giteeEnv);
  let listing = null;
  const release = { id: 9, tag_name: info.tag, prerelease: true,
    body: `Source: ${info.commit}\n${files.get("SHA256SUMS")}` };
  const writes = [];
  t.mock.method(globalThis, "fetch", (url, options) => {
    if (options.method !== "GET") writes.push(options.method);
    if (url.pathname.endsWith("/tags")) return Response.json([{ name: info.tag, commit: info.commit }]);
    if (url.pathname.endsWith("/attach_files")) {
      if (Array.isArray(listing) && url.searchParams.get("page") === "1") {
        return Response.json(Array.from({ length: 100 }, (_, i) => ({ name: `other-${i}`, id: i + 1 })));
      }
      return Response.json(listing);
    }
    if (url.pathname.endsWith("/attach_files/101/download")) return new Response("conflicting bytes");
    return Response.json(release);
  });
  await assert.rejects(publish(remote, info, files), /Read release failed/);
  listing = [{ id: 101, name: "wslctl.exe" }];
  await assert.rejects(publish(remote, info, files), /conflicting release asset/);
  assert.deepEqual(writes, []);
});

test("read retries respect rate limits and stop after three attempts on timeouts or temporary failures", async (t) => {
  const remote = client("cnb", { CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" });
  const delays = [];
  t.mock.method(globalThis, "setTimeout", (resolve, delay) => {
    delays.push(delay);
    queueMicrotask(resolve);
  });
  const statuses = [429, 503, 404, 404, 406];
  const requests = [];
  t.mock.method(globalThis, "fetch", (url, options) => {
    assert.equal(options.method, "GET");
    requests.push(url.pathname);
    const status = statuses.shift();
    if (!status) throw new DOMException("hidden signed URL", "TimeoutError");
    return new Response(null, { status, headers: status === 429 ? { "Retry-After": "3" } : {} });
  });
  await assert.rejects(publish(remote, info, files), /Read main failed \(HTTP 406\)/);
  assert.deepEqual(delays, [3000, 2000]);
  assert.equal(requests.length, 5);
  assert.equal(new Set(requests.slice(0, 3)).size, 1);
  await assert.rejects(publish(remote, info, files), /Read tag failed \(timeout\)/);
  assert.equal(requests.length, 8);
  assert.deepEqual(delays, [3000, 2000, 1000, 2000]);
});

test("missing tags do not mask release query errors and failed creates are never replayed", async (t) => {
  const remote = client("cnb", { CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" });
  const requests = [];
  let status;
  t.mock.method(globalThis, "fetch", (url, options) => {
    requests.push(options.method);
    if (url.pathname.includes("/git/tags/")) return new Response(null, { status: 404 });
    if (url.pathname.endsWith("/branches/main")) return Response.json({ commit: { sha: info.commit } });
    if (options.method === "POST") return new Response("private message", { status: 503 });
    return new Response("sensitive error details", { status, headers: { "Retry-After": "300" } });
  });
  for (status of [401, 403, 406, 429]) {
    await assert.rejects(publish(remote, info, files), { message: `Read release failed (HTTP ${status})` });
    assert.deepEqual(requests.splice(0), ["GET", "GET"]);
  }
  status = 404;
  await assert.rejects(publish(remote, info, files), { message: "Create tag failed (HTTP 503)" });
  assert.deepEqual(requests, ["GET", "GET", "GET", "POST"]);
});

test("permanent errors during an upload do not cause a second write or disclose provider output", async () => {
  let writes = 0;
  let release;
  const remote = {
    tagCommit: () => info.commit,
    find: () => release,
    create(fields) { release = { ...fields, id: 1, assets: [] }; },
    upload() {
      writes++;
      throw Object.assign(new Error("https://storage.invalid/?signature=secret"),
        { status: 1, stderr: Buffer.from("gh: private server response (HTTP 406)") });
    },
  };
  await assert.rejects(publish(remote, info, files), { message: "Upload wslctl.exe failed (HTTP 406)" });
  assert.equal(writes, 1);
});

test("delayed release listings retry reads without repeating successful writes", async (t) => {
  t.mock.method(globalThis, "setTimeout", (resolve) => queueMicrotask(resolve));
  const uploads = [];
  let release, creates = 0, reads = 0;
  const remote = {
    tagCommit: () => info.commit,
    create(fields) {
      creates++;
      release = { ...fields, id: 1, assets: [] };
    },
    find() {
      if (!release) return undefined;
      if (++reads === 1) throw Object.assign(new Error(), { status: 503 });
      if (reads === 2) return undefined;
      if (reads === 4) return { ...release, assets: release.assets.slice(0, 2) };
      return release;
    },
    upload(_release, name, bytes) {
      uploads.push(name);
      release.assets.push({ name, bytes });
    },
    download: (_release, asset) => asset.bytes,
  };
  assert.equal(await publish(remote, info, files), "published");
  assert.equal(creates, 1);
  assert.equal(reads, 5);
  assert.deepEqual(uploads, [...files.keys()]);
});

test("WSL installer pins require one official, stable, digest-bound asset per architecture", async () => {
  const { runtime, pins } = await import("./setup/wsl.mjs");
  const stable = runtime();
  const release = { tag_name: stable.version, draft: false, prerelease: false,
    assets: stable.assets.map(a => ({ name: a.name, size: a.size, browser_download_url: a.url, digest: "sha256:" + a.sha256 })) };
  assert.deepEqual(pins(release), stable);
  assert.throws(() => pins({ ...release, prerelease: true }), /stable/);
  assert.throws(() => pins({ ...release, assets: release.assets.slice(0, 2) }), /Invalid/);
  assert.throws(() => pins({ ...release, assets: release.assets.concat(release.assets[0]) }), /Invalid/);
  for (const bad of [{ digest: "" }, { size: -1 }, { browser_download_url: "https://example.com/test" }]) {
    const assets = structuredClone(release.assets);
    Object.assign(assets[2], bad);
    assert.throws(() => pins({ ...release, assets }), /Invalid/);
  }
});
