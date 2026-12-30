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
  } else if (platform === "gitee") {
    if (env.GITEE_PULL_ID || env.GITEE_SOURCE_BRANCH || env.GITEE_SOURCE_COMMIT) {
      throw new Error("Gitee Go pull request detected. Run validation only.");
    }
    if (env.GITEE_TAG) throw new Error("GITEE_TAG is set. Disable tag triggers for the release pipeline.");
    if (!["main", "refs/heads/main"].includes(env.GITEE_BRANCH)) {
      throw new Error("Expected GITEE_BRANCH to identify main. Check the Gitee Go push trigger.");
    }
    commit = env.GITEE_COMMIT;
  } else if (platform === "cnb" && env.CNB_EVENT === "push" && env.CNB_BRANCH === "main") {
    commit = env.CNB_COMMIT;
  }
  if (!/^[0-9a-f]{40}$/.test(commit)) {
    if (platform === "gitee") throw new Error("Expected a full commit SHA in GITEE_COMMIT.");
    throw new Error("Expected a main push with a full commit SHA");
  }
  return commit;
}

export function repository(platform, env = process.env) {
  const name = { github: env.GITHUB_REPOSITORY, gitee: env.WSLCTL_GITEE_REPO, cnb: env.CNB_REPO_SLUG }[platform];
  if (!name || !/^[\w.-]+(?:\/[\w.-]+)+$/.test(name) || (platform === "gitee" && name.split("/").length !== 2)
      || name.split("/").some((part) => part === "." || part === "..")) {
    if (platform === "gitee") throw new Error("Set WSLCTL_GITEE_REPO to the owner/repository path from the Gitee URL.");
    throw new Error("Invalid repository path");
  }
  // Gitee Go can report a display name. metadata() also checks the full checkout origin.
  if (platform === "gitee") {
    if (!env.GITEE_REPO?.trim()) throw new Error("Missing GITEE_REPO. Check the Gitee Go checkout.");
    if (env.GITEE_REPO.includes("/") && env.GITEE_REPO !== name) {
      throw new Error("GITEE_REPO differs from WSLCTL_GITEE_REPO. Check the owner and repository path.");
    }
  }
  return name;
}

// Never include the remote URL in an error. The checkout may use an embedded job credential.
export function checkGiteeOrigin(repo, origin) {
  let url;
  try {
    url = new URL(origin.replace(/^git@gitee\.com:/, "ssh://git@gitee.com/"));
  } catch {
    throw new Error("Invalid Gitee checkout origin");
  }
  if (!["https:", "ssh:"].includes(url.protocol) || url.hostname !== "gitee.com"
      || url.search || url.hash || url.pathname.replace(/(?:\.git)?\/?$/, "") !== `/${repo}`) {
    throw new Error("Gitee checkout origin differs from WSLCTL_GITEE_REPO");
  }
}

export function metadata(platform) {
  const version = versionOf(readFileSync("Cargo.toml", "utf8"));
  const tag = `v${version}`;
  const archive = `wslctl-${version}-windows-x64.zip`;
  if (platform === "--local") return { tag, archive, commit: "local working tree" };
  const commit = mainPush(platform);
  const repo = repository(platform);
  const git = (...args) => {
    try {
      return execFileSync("git", args, { encoding: "utf8", stdio: "pipe" }).trim();
    } catch (error) {
      if (platform !== "gitee") throw error;
      // Git's stderr can contain an authenticated checkout URL.
      if (args[0] === "remote") throw new Error("Cannot read origin. Check the Gitee Go Git checkout.");
      if (args[0] === "rev-parse") throw new Error("Cannot read HEAD from the Gitee Go checkout.");
      if (error.status === 1) throw new Error("Gitee checkout has tracked changes since HEAD.");
      throw new Error("Cannot verify tracked files in the Gitee Go checkout.");
    }
  };
  if (platform === "gitee") {
    checkGiteeOrigin(repo, git("remote", "get-url", "origin"));
  }
  const head = git("rev-parse", "--verify", "HEAD");
  if (commit !== head) throw new Error("Push and checkout commit differ");
  git("diff", "--quiet", "HEAD", "--");
  return { tag, archive, commit };
}

if (import.meta.main) {
  try {
    const { tag, commit } = metadata(process.argv[2]);
    console.log(`Verified main push for ${tag} at ${commit}`);
  } catch (error) {
    console.error(error.status === undefined ? error.message : "Cannot verify Git checkout, origin or clean working tree");
    process.exitCode = 1;
  }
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
