import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { lstatSync, readFileSync } from "node:fs";

export const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
export const executables = ["wslctl.exe", "wslctl-cli.exe"];

export function versionOf(manifest) {
  const section = manifest.split("[workspace.package]")[1]?.split("[")[0];
  const version = section?.match(/^version\s*=\s*"([^"]+)"\s*$/m)?.[1];
  if (!/^\d+\.\d+\.\d+(-(alpha|beta|rc)\.\d+)?$/.test(version)) {
    throw new Error("Unsupported workspace version");
  }
  return version;
}

// Gitee Go reports the target branch and target commit even for a pull request.
export function mainPush(platform, env = process.env) {
  let commit;
  if (platform === "github" && env.GITHUB_SERVER_URL === "https://github.com"
      && env.GITHUB_EVENT_NAME === "push" && env.GITHUB_REF === "refs/heads/main") {
    commit = env.GITHUB_SHA;
  } else if (platform === "gitee" && ["main", "refs/heads/main"].includes(env.GITEE_BRANCH)
      && !env.GITEE_PULL_ID && !env.GITEE_SOURCE_BRANCH && !env.GITEE_TAG) {
    commit = env.GITEE_COMMIT;
  } else if (platform === "cnb" && env.CNB_EVENT === "push" && env.CNB_BRANCH === "main") {
    commit = env.CNB_COMMIT;
  }
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Error("Expected a main push with a full commit SHA");
  return commit;
}

export function metadata(platform) {
  const version = versionOf(readFileSync("Cargo.toml", "utf8"));
  const tag = `v${version}`;
  const archive = `wslctl-${version}-windows-x64.zip`;
  if (platform === "--local") return { tag, archive, commit: "local working tree" };
  const commit = mainPush(platform);
  const head = execFileSync("git", ["rev-parse", "--verify", "HEAD"], { encoding: "utf8" }).trim();
  if (commit !== head) throw new Error("Push and checkout commit differ");
  execFileSync("git", ["diff", "--quiet", "HEAD", "--"]);
  return { tag, archive, commit };
}

export function verifyExe(data, name, agent) {
  const pe = data.readUInt32LE(60);
  if (!executables.includes(name) || data.readUInt16LE(0) !== 0x5a4d
      || data.readUInt32LE(pe) !== 0x4550 || data.readUInt16LE(pe + 4) !== 0x8664
      || data.readUInt16LE(pe + 24) !== 0x20b
      || data.readUInt16LE(pe + 92) !== (name === executables[0] ? 2 : 3)) {
    throw new Error(`Wrong Windows x64 executable or subsystem: ${name}`);
  }
  if (agent && (!agent.length || !data.includes(agent))) {
    throw new Error(`Current Linux agent missing from ${name}`);
  }
}

export function sums(files) {
  return [...files].map(([name, bytes]) => `${hash(bytes)}  ${name}\n`).join("");
}

export function readBundle({ tag, archive, commit }, directory = "dist") {
  const files = new Map();
  const zip = `${directory}/${archive}`;
  for (const name of [...executables, archive]) {
    const path = `${directory}/${name}`;
    if (!lstatSync(path).isFile()) throw new Error("Invalid release file");
    files.set(name, readFileSync(path));
  }
  const list = execFileSync("unzip", ["-Z1", zip], { encoding: "utf8" }).trim().split("\n");
  if (list.length !== new Set(list).size) throw new Error("Duplicate archive entry");
  const read = (name) => execFileSync("unzip", ["-p", zip, name], { maxBuffer: 128 << 20 });
  const build = read("BUILD.txt").toString().split("\n");
  if (build[0] !== `wslctl ${tag}` || build[1] !== `Source: ${commit}`) {
    throw new Error("Build identity mismatch");
  }
  for (const exe of executables) {
    verifyExe(files.get(exe), exe);
    if (!files.get(exe).equals(read(exe))) throw new Error("Executable mismatch inside ZIP");
  }
  const checksum = readFileSync(`${directory}/SHA256SUMS`);
  if (sums(files) !== checksum.toString()) throw new Error("SHA256SUMS mismatch");
  files.set("SHA256SUMS", checksum);
  return files;
}
