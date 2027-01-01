import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { linkSync, lstatSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";

const catalog = JSON.parse(readFileSync("catalog/base.json", "utf8"));
const { versions, sha256 } = catalog.items.find((item) => item.id === "fnm");
const version = versions.fnm;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("Invalid fnm version");

const destination = "assets/fnm/fnm-linux.zip";
const size = 3360953;
const vendor = `scripts/ci/vendor/fnm-v${version}-linux-x64.zip`;

class ResourceError extends Error {}

function verify(path, digest, length, label = path) {
  const stat = lstatSync(path, { throwIfNoEntry: false });
  if (!stat?.isFile()) throw new ResourceError(`Missing or invalid file: ${label}`);
  if (length && stat.size !== length) throw new ResourceError(`Size mismatch: ${label} (expected ${length} bytes)`);
  const bytes = readFileSync(path);
  if (createHash("sha256").update(bytes).digest("hex") !== digest) {
    throw new ResourceError(`SHA-256 mismatch: ${label}`);
  }
  return bytes;
}

async function download(url) {
  const source = URL.parse(url);
  if (source?.protocol !== "https:" || source.username || source.password || source.search || source.hash) {
    throw new ResourceError("Provide a credential-free HTTPS URL for the pinned fnm archive");
  }
  // curl --retry on stdout can concatenate partial ZIPs. Each attempt owns a new buffer.
  for (let attempt = 1; attempt <= 3; attempt++) {
    // spawnSync counts both the archive on stdout and curl's three status digits on stderr.
    const result = spawnSync("curl", ["-q", "--globoff", "--fail", "--silent", "--location",
      "--proto", "=https", "--proto-redir", "=https", "--max-time", "180",
      "--write-out", "%{stderr}%{http_code}", source.href], { maxBuffer: size + 3 });
    if (result.error || result.signal) {
      throw new ResourceError(`fnm download failed (${result.error?.code || result.signal})`);
    }
    if (result.status === 0) return result.stdout;
    // Never print the command, a signed redirect, stderr text or binary data.
    const http = result.stderr.toString().trim();
    const detail = /^\d{3}$/.test(http) ? `, HTTP ${http}` : "";
    const message = `fnm download attempt ${attempt}/3 failed (curl ${result.status}${detail})`;
    const transient = result.status === 28 ||
      (result.status === 22 && ["408", "429", "500", "502", "503", "504"].includes(http));
    if (!transient || attempt === 3) throw new ResourceError(message);
    console.warn(message);
    await delay(attempt * 1000);
  }
}

async function loadArchive() {
  const { WSLCTL_FNM_CACHE: cache, WSLCTL_FNM_URL: url, WSLCTL_CI_PLATFORM: platform } = process.env;
  if (cache) {
    console.log(`fnm ${version} source: configured cache`);
    return verify(cache, sha256.linux, size, "WSLCTL_FNM_CACHE");
  }
  if (!url && platform === "gitee") {
    console.log(`fnm ${version} source: Gitee offline archive`);
    return verify(vendor, sha256.linux, size);
  }
  console.log(`fnm ${version} source: ${url ? "configured HTTPS mirror" : "GitHub Releases"}`);
  return download(url || `https://github.com/Schniz/fnm/releases/download/v${version}/fnm-linux.zip`);
}

async function prepare() {
  verify(`assets/fnm/fnm-v${version}-source.tar.gz`,
    "224081a677a02acd9f972885e824a98fa3843f5b778b28400ad5af97752f6127");
  verify("assets/ohmyzsh/snapshot.tar.gz", readFileSync("assets/ohmyzsh/sha256", "utf8").trim());

  if (lstatSync(destination, { throwIfNoEntry: false })) {
    console.log(`fnm ${version} source: existing build archive`);
  } else {
    const bytes = await loadArchive();
    const dir = mkdtempSync(`${destination}.`);
    const tmp = `${dir}/archive.zip`;
    try {
      writeFileSync(tmp, bytes, { flag: "wx", mode: 0o600 });
      verify(tmp, sha256.linux, size, "fnm archive");
      // Only publish verified bytes. Never replace a concurrent builder's file.
      try {
        linkSync(tmp, destination);
      } catch (error) {
        if (error.code !== "EEXIST") throw error;
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
  verify(destination, sha256.linux, size);
  console.log(`Verified fnm ${version} (${size} bytes, SHA-256), corresponding source and Oh My Zsh snapshot`);
}

try {
  await prepare();
  if (!process.argv.includes("--fnm-only")) {
    const { runtime } = await import("./runtime-resources.mjs");
    try {
      runtime(catalog.items.find(item => item.id === "fnm"));
    } catch (e) {
      throw new ResourceError(e.code || e.message);
    }
  }
} catch (error) {
  const detail = error instanceof ResourceError ? error.message : error.code || "unexpected error";
  console.error(`Resource preparation failed: ${detail}`);
  process.exitCode = 1;
}
