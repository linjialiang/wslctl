import { createHash } from "node:crypto";
import { linkSync, lstatSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

const catalog = JSON.parse(readFileSync("catalog/base.json", "utf8"));
const { versions, sha256 } = catalog.items.find((item) => item.id === "fnm");
const version = versions.fnm;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("Invalid fnm version");

function verify(path, digest, size) {
  const stat = lstatSync(path);
  if (!stat.isFile() || (size && stat.size !== size)
      || createHash("sha256").update(readFileSync(path)).digest("hex") !== digest) {
    throw new Error(`Integrity check failed: ${path}`);
  }
}

verify(`assets/fnm/fnm-v${version}-source.tar.gz`,
  "224081a677a02acd9f972885e824a98fa3843f5b778b28400ad5af97752f6127");
verify("assets/ohmyzsh/snapshot.tar.gz", readFileSync("assets/ohmyzsh/sha256", "utf8").trim());

const destination = "assets/fnm/fnm-linux.zip";
const size = 3360953;

function download() {
  const source = new URL(process.env.WSLCTL_FNM_URL ||
    `https://github.com/Schniz/fnm/releases/download/v${version}/fnm-linux.zip`);
  if (source.protocol !== "https:" || source.username || source.password || source.search || source.hash) {
    throw new Error("Provide a credential-free HTTPS URL for the pinned fnm archive");
  }
  return execFileSync("curl", ["-q", "--fail", "--silent", "--show-error", "--location",
    "--proto", "=https", "--proto-redir", "=https", "--retry", "2", "--max-time", "180", source.href],
    { maxBuffer: size + 1 });
}

if (!lstatSync(destination, { throwIfNoEntry: false })) {
  const tmp = `${destination}.${process.pid}`;
  // Validate before making the archive visible to include_bytes!. Link never replaces an existing file.
  const bytes = process.env.WSLCTL_FNM_CACHE ? readFileSync(process.env.WSLCTL_FNM_CACHE) : download();
  writeFileSync(tmp, bytes, { flag: "wx", mode: 0o600 });
  try {
    verify(tmp, sha256.linux, size);
    try {
      linkSync(tmp, destination);
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
    }
  } finally {
    unlinkSync(tmp);
  }
}
verify(destination, sha256.linux, size);
console.log(`Verified fnm ${version}, corresponding source and Oh My Zsh snapshot`);
