import { execFileSync } from "node:child_process";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync,
  rmSync, utimesSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { executables, hash, metadata, readBundle, sums, verifyExe } from "./files.mjs";

if (process.argv.length !== 3 || !["--local", "github", "gitee", "cnb"].includes(process.argv[2])) {
  throw new Error("Usage: node scripts/ci/package/bundle.mjs --local|github|gitee|cnb");
}
const local = process.argv[2] === "--local";
const info = metadata(process.argv[2]);
const target = process.env.CARGO_TARGET_DIR || "target";
const agent = readFileSync(join(target, "x86_64-unknown-linux-musl/release/wslctl-agent"));
if (agent.toString("hex", 0, 6) !== "7f454c460201" || agent.readUInt16LE(18) !== 62) {
  throw new Error("Invalid Linux x64 agent");
}
const timestamp = local ? new Date() : new Date(1000 * Number(
  execFileSync("git", ["show", "-s", "--format=%ct", "HEAD"], { encoding: "utf8" })));
const compiler = execFileSync("rustc", ["--version"], { encoding: "utf8" }).trim();
const note = [
  `wslctl ${info.tag}`, `Source: ${info.commit}`, "Windows x64 / unsigned",
  compiler, `Linux agent SHA256: ${hash(agent)}`, "",
].join("\n");
const version = JSON.parse(readFileSync("catalog/base.json")).items
  .find((item) => item.id === "fnm").versions.fnm;
const docs = [
  "LICENSE.txt", "README.md", "README-CN.md", "AGENTS.md", "AGENTS-CN.md", "CHANGELOG.md",
  ...readdirSync("docs", { recursive: true })
    .filter((item) => !item.startsWith(".") && item.endsWith(".md"))
    .sort().map((item) => join("docs", item)),
  "assets/fnm/LICENSE", "assets/fnm/README.md",
  `assets/fnm/fnm-v${version}-source.tar.gz`, "assets/ohmyzsh/LICENSE.txt",
  "assets/ohmyzsh/README.md", "assets/ohmyzsh/sha256",
];

mkdirSync("dist", { recursive: true });
const stage = mkdtempSync(resolve("dist", ".pack-"));
try {
  const files = new Map();
  for (const exe of executables) {
    const binary = readFileSync(join(target, "x86_64-pc-windows-gnu/release", exe));
    verifyExe(binary, exe, agent);
    files.set(exe, binary);
    writeFileSync(join(stage, exe), binary);
  }
  writeFileSync(join(stage, "BUILD.txt"), note);
  for (const path of docs) cpSync(path, join(stage, path));
  const entries = [...executables, "BUILD.txt", ...docs];
  for (const path of entries) {
    chmodSync(join(stage, path), 0o644);
    utimesSync(join(stage, path), timestamp, timestamp);
  }
  execFileSync("zip", ["-Xq", info.archive, ...entries], {
    cwd: stage, env: { PATH: process.env.PATH, TZ: "UTC" },
  });
  execFileSync("unzip", ["-tq", info.archive], { cwd: stage });
  files.set(info.archive, readFileSync(join(stage, info.archive)));
  writeFileSync(join(stage, "SHA256SUMS"), sums(files));
  const verified = readBundle(info, stage);
  for (const name of verified.keys()) renameSync(join(stage, name), join("dist", name));
  console.log(note + sums(files));
} finally {
  rmSync(stage, { recursive: true, force: true });
}
