// Offline inputs are derived solely from authenticated, fixed releases.
// Neither the mirror nor a previously populated build directory is trusted.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";

const dir = "assets/offline";
const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");
export function verifyAsset(bytes, digest, size, name) {
  if (bytes.length !== size) throw new Error(`Size mismatch: ${name}`);
  const actual = digest.startsWith("sha512-")
    ? "sha512-" + createHash("sha512").update(bytes).digest("base64")
    : sha(bytes);
  if (actual !== digest) throw new Error(`Integrity mismatch: ${name}`);
  return bytes;
}
function regular(path) {
  if (!lstatSync(path).isFile()) throw new Error("Expected a regular resource file");
  return readFileSync(path);
}
function publish(name, data) {
  const dest = join(dir, name);
  if (!existsSync(dest)) {
    const tmp = mkdtempSync(join(dir, ".build-"));
    try {
      const path = join(tmp, "data");
      writeFileSync(path, data, { mode: 0o600, flag: "wx" });
      try { linkSync(path, dest); } catch (e) { if (e.code !== "EEXIST") throw e; }
    } finally { rmSync(tmp, { recursive: true, force: true }); }
  }
  if (sha(regular(dest)) !== sha(data)) throw new Error(`Stale offline input: ${name}`);
}
function tool(name, args, input) {
  const result = spawnSync(name, args, {
    input, env: { PATH: process.env.PATH, LC_ALL: "C" }, maxBuffer: 32 << 20,
  });
  if (result.status !== 0 || result.error || !result.stdout.length) throw new Error(`Failed to prepare offline inputs with ${name}`);
  return result.stdout;
}
export function urls(platform, root, suffix) {
  if (platform !== "gitee") return [root + suffix];
  const mirrors = root === "https://nodejs.org/dist"
    ? ["https://npmmirror.com/mirrors/node", "https://mirrors.cloud.tencent.com/nodejs-release"]
    : ["https://registry.npmmirror.com", "https://mirrors.tencent.com/npm"];
  return [...mirrors, root].map(base => base + suffix);
}
// Mirrors may lag a release or deny access from the current runner. Never
// switch sources on certificate, protocol, size or integrity errors.
export function canRetry(status, http) {
  return [5, 6, 7, 18, 28, 52, 55, 56, 92].includes(status)
    || (status === 22 && ["403", "404", "408", "429", "500", "502", "503", "504"].includes(http));
}
function asset(name, root, suffix, digest, length) {
  const verify = data => verifyAsset(data, digest, length, name);
  const file = join(dir, name);
  if (existsSync(file)) return verify(regular(file));
  const cache = process.env.WSLCTL_RUNTIME_CACHE;
  if (cache) {
    const bytes = verify(regular(join(cache, name)));
    publish(name, bytes);
    return bytes;
  }
  const sources = urls(process.env.WSLCTL_CI_PLATFORM, root, suffix);
  if (sources.length === 1) sources.push(sources[0]); // One clean retry for transient network failures.
  for (const [attempt, url] of sources.entries()) {
    const { status, stdout, stderr, error, signal } = spawnSync("curl", ["-q", "--globoff", "--fail", "--silent", "--location",
      "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "12",
      "--max-time", "240", "--speed-time", "30", "--speed-limit", "16384",
      "--write-out", "%{stderr}%{http_code}", url], { maxBuffer: length + 3 });
    if (error || signal) throw new Error(`${name}: curl failed (${error?.code || signal})`);
    if (status !== 0) {
      const code = stderr.toString().trim();
      const http = /^\d{3}$/.test(code) ? code : "unknown";
      const message = `${name}: download ${attempt + 1}/${sources.length} failed (curl ${status}, HTTP ${http})`;
      if (!canRetry(status, http)) throw new Error(message);
      console.warn(message);
      continue;
    }
    verify(stdout);
    publish(name, stdout);
    return stdout;
  }
  throw new Error(`Cannot fetch pinned ${name}. Set WSLCTL_RUNTIME_CACHE to a verified input directory.`);
}
export function runtime({ versions, sha256, integrity }) {
  const { node, pnpm } = versions;
  if (![node, pnpm].every(v => /^\d+\.\d+\.\d+$/.test(v))) throw new Error("Invalid runtime version");
  mkdirSync(dir, { recursive: true });
  if (!lstatSync(dir).isDirectory()) throw new Error("Invalid runtime directory");
  const npm = "https://registry.npmjs.org";
  asset("node.tar.xz", "https://nodejs.org/dist", `/v${node}/node-v${node}-linux-x64.tar.xz`, sha256["node-xz"], 34979808);
  asset("pnpm.tgz", npm, `/pnpm/-/pnpm-${pnpm}.tgz`, integrity.pnpm, 1317389);
  const native = asset("native.tgz", npm, `/@pnpm/exe.linux-x64/-/exe.linux-x64-${pnpm}.tgz`,
    integrity["pnpm-linux-x64"], 29416560);
  const output = "native.tar.xz";
  if (!existsSync(join(dir, output))) {
    const bytes = tool("xz", ["-c", "-6", "-T1"], gunzipSync(native, { maxOutputLength: 192 << 20 }));
    publish(output, verifyAsset(bytes, sha256["pnpm-native-xz"], 19072700, output));
  }
  verifyAsset(regular(join(dir, output)), sha256["pnpm-native-xz"], 19072700, output);
  for (const [from, entry, name] of [
    ["node.tar.xz", `node-v${node}-linux-x64/LICENSE`, "node-LICENSE"],
    ["pnpm.tgz", "package/THIRD-PARTY-NOTICES.md", "pnpm-NOTICES.md"],
    ["native.tgz", "package/THIRD-PARTY-NOTICES.md", "native-NOTICES.md"],
    ["native.tgz", "package/LICENSE", "pnpm-LICENSE"],
  ]) publish(name, tool("tar", ["-xOf", join(dir, from), entry]));
  console.log(`Verified offline Node.js ${node}, pnpm ${pnpm}, Linux x64 dependency and notices`);
}
