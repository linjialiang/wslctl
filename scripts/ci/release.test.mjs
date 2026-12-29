import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { syncBuiltinESMExports } from "node:module";
import { test } from "node:test";
import { executables, verifyExe, versionOf } from "./package/files.mjs";
import { client } from "./publish/clients.mjs";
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
  assert.throws(() => verifyExe(data, executables[1], agent), /subsystem/);
  data.writeUInt16LE(3, 156);
  verifyExe(data, executables[1], agent);
  data.writeUInt16LE(0xaa64, 68);
  assert.throws(() => verifyExe(data, executables[1], agent), /Wrong/);
});

const info = { tag: "v0.1.0-beta.2", commit: "b".repeat(40) };
const files = new Map([...executables, "app.zip", "SHA256SUMS"]
  .map((name) => [name, Buffer.from(name)]));

test("GitHub publishes a verified draft once and never overwrites attachments", async (t) => {
  const remote = client("github", { GH_TOKEN: "fixture", GITHUB_REPOSITORY: "org/repo",
    GITHUB_SERVER_URL: "https://github.com" });
  const releases = [];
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
        assert(args.includes("--verify-tag") && args.includes("--draft") && args.includes("--prerelease"));
        releases.push({ id: 1, tag_name: info.tag, draft: true, prerelease: true,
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
    await publish(remote, info, files);
    await publish(remote, info, files);
    assert.equal(releases.length, 1);
    assert.equal(releases[0].draft, false);
    assert.equal(releases[0].assets.length, files.size);
  } finally {
    commands.mock.restore();
    syncBuiltinESMExports();
  }
});

test("partial publication retries missing files only and detects conflicts before writing", async () => {
  const uploaded = [];
  let release;
  const remote = {
    verifyTag: () => true,
    find: () => release,
    create(fields) {
      assert.equal(fields.prerelease, true);
      release = { ...fields, id: 1, assets: [] };
      return release;
    },
    upload(_release, name, bytes) {
      uploaded.push(name);
      release.assets.push({ name, bytes });
      if (uploaded.length === 1) throw new Error("Acknowledgement lost");
    },
    download: (_release, asset) => asset.bytes,
  };
  await publish(remote, info, files);
  assert.deepEqual(uploaded, [...files.keys()]);
  await publish(remote, info, files);
  assert.equal(uploaded.length, files.size);
  const rebuilt = new Map(files).set("SHA256SUMS", Buffer.from("another build"));
  await assert.rejects(publish(remote, info, rebuilt), /checksum manifest/);
  release.assets.shift();
  release.assets[0].bytes = Buffer.from("different");
  await assert.rejects(publish(remote, info, files), /conflicting/);
  assert.equal(uploaded.length, files.size);
  remote.verifyTag = () => false;
  await assert.rejects(publish(remote, info, files), /Remote tag mismatch/);
});

for (const platform of ["gitee", "cnb"]) {
  test(`${platform} verifies the upstream tag, uploads and re-downloads the exact bytes`, async (t) => {
    const env = { WSLCTL_GITEE_REPO: "owner/project", WSLCTL_GITEE_TOKEN: "fixture",
      CNB_REPO_SLUG: "org/repo", CNB_TOKEN: "fixture" };
    const remote = client(platform, env);
    let release;
    const assets = [];
    const bytes = new Map();
    t.mock.method(globalThis, "fetch", async (input, options) => {
      const url = new URL(input);
      const path = decodeURIComponent(url.pathname);
      if (url.hostname === "cache.example.org") {
        assert.equal(options.headers?.Authorization, undefined);
        if (options.method === "PUT") {
          bytes.set(path.slice(1), options.body);
          return new Response(null);
        }
        return new Response(bytes.get(path.slice(1)));
      }
      assert.equal(options.headers.Authorization, "Bearer fixture");
      const tag = { name: info.tag, commit: { sha: info.commit } };
      if (path.endsWith("/tags")) return Response.json([tag]);
      if (path.includes("/git/tags/")) return Response.json(tag);
      if (path.includes("/releases/tags/")) {
        return release ? Response.json({ ...release, assets }) : new Response(null, { status: 404 });
      }
      if (path.endsWith("/releases")) {
        const body = platform === "gitee" ? Object.fromEntries(options.body) : JSON.parse(options.body);
        release = { ...body, id: 7, prerelease: String(body.prerelease) === "true" };
        return Response.json(release);
      }
      if (path.endsWith("attach_files")) {
        if (options.method !== "POST") return Response.json(assets);
        const file = options.body.get("file");
        bytes.set(file.name, Buffer.from(await file.arrayBuffer()));
        const asset = { name: file.name, id: file.name };
        assets.push(asset);
        return Response.json(asset);
      }
      if (path.endsWith("asset-upload-url")) {
        const body = JSON.parse(options.body);
        assert.equal(body.overwrite, false);
        assert.equal(body.ttl, 0);
        return Response.json({ upload_url: `https://cache.example.org/${body.asset_name}`,
          verify_url: `https://api.cnb.cool/org/repo/-/releases/7/confirm/${body.asset_name}` });
      }
      if (path.includes("/confirm/")) {
        const name = path.split("/").at(-1);
        assets.push({ name });
        return new Response(null);
      }
      if (path.includes(`/releases/download/${info.tag}/`)) {
        return Response.redirect(`https://cache.example.org/${path.split("/").at(-1)}`, 302);
      }
      if (path.endsWith("/download")) {
        return Response.redirect(`https://cache.example.org/${path.split("/").at(-2)}`, 302);
      }
      throw new Error(`Unexpected endpoint ${path}`);
    });
    await publish(remote, info, files);
    assert.deepEqual(bytes, files);
    await publish(remote, info, files);
    assert.equal(assets.length, files.size);
  });
}
