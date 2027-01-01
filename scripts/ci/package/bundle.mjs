import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { executables, hash, metadata, readBundle, sums, verifyExe } from "./files.mjs";
import { runtime } from "../setup/wsl.mjs";

if (process.argv.length !== 3 || !["--local", "github", "gitee", "cnb"].includes(process.argv[2])) {
  throw new Error("Usage: node scripts/ci/package/bundle.mjs --local|github|gitee|cnb");
}
const info = metadata(process.argv[2]);
const target = process.env.CARGO_TARGET_DIR || "target";
const agent = readFileSync(join(target, "x86_64-unknown-linux-musl/release/wslctl-agent"));
if (agent.toString("hex", 0, 6) !== "7f454c460201" || agent.readUInt16LE(18) !== 62) {
  throw new Error("Invalid Linux x64 agent");
}
const compiler = execFileSync("rustc", ["--version"], { encoding: "utf8" }).trim();
const wsl = runtime();
const labels = ["x64 MSI · Intel / AMD", "ARM64 MSI · Windows on Arm", "x64 + ARM64 · MSIXBundle"];
const note = [
  `# wslctl ${info.tag}`, "", `Source: ${info.commit}`, "",
  "Windows x64 · Unsigned / 未签名", "", compiler, "", `Linux agent SHA256: ${hash(agent)}`, "",
  "## 选择程序 / Choose a program", "",
  "- **wslctl.exe** • 精简图形版，在线安装软件。 / Lightweight GUI for online installation.",
  "- **wslctl-offline.exe** • 图形版，内置 fnm、Oh My Zsh、Node.js LTS 和 pnpm。 / GUI with these four tools included. Export licenses and fnm source from About / 在「关于」中导出许可和 fnm 源码。",
  "- **wslctl-cli.exe** • 精简命令行版，运行 `wslctl-cli.exe --help` 查看帮助。 / Lightweight CLI. Keep a GUI alongside it for sign-in startup / 配置登录自启需要同目录的图形版。",
  "", "运行前用 PowerShell 校验所选文件，与同一版本的 SHA256SUMS 对比。 / Check your download against SHA256SUMS before running.", "",
  "~~~powershell", "Get-FileHash .\\wslctl*.exe -Algorithm SHA256", "~~~", "",
  "## WSL 运行时 / Microsoft WSL", "",
  "仅在缺少运行时或需要升级时选择一个安装包。wslctl 支持 Windows x64，ARM64 MSI 供对应设备手动安装。",
  "Choose one package if WSL needs installation or updating. wslctl targets Windows x64. Install ARM64 MSI manually on Windows on Arm.", "",
  "将保留原名的 x64 MSI 或双架构 MSIXBundle 放到离线 GUI 同目录，也可在步骤 2 浏览选择。双架构包只提取 x64 安装程序。",
  "Keep the original x64 MSI or dual-architecture bundle beside the offline GUI, or browse for it at step 2. Only the x64 installer is extracted from a bundle.", "",
  "发行版、Windows 功能和系统依赖可能仍需网络。 / Distributions, Windows features and OS packages may still require Internet access.", "",
  `[微软最新正式版 / Latest stable release](https://github.com/microsoft/WSL/releases/latest) · ${wsl.version}`, "",
  ...wsl.assets.flatMap((a, i) => [`- [${labels[i]}](${a.url}) · ${a.size} bytes`, `  SHA-256 \`${a.sha256}\``, ""]),
  "## 开始使用 / First run", "",
  "先做安装前检查，再按向导启用功能、准备 WSL、注册发行版。Debian 支持开发工具。其他发行版可通过账号管理配置用户与 SSH。",
  "Run Preflight, enable the platform, prepare WSL and register a distribution. Debian supports developer tools. Other distributions also offer account and SSH management.", "",
  "安装出现部分完成时，在软件管理中补装待处理项。妥善保管包含明文密码的账号导出文件。",
  "Retry deferred tools in Software management. Keep exported credentials private as they contain plaintext passwords.", "",
  readFileSync("LICENSE.txt", "utf8"),
].join("\n");

mkdirSync("dist", { recursive: true });
const resources = ["fnm/fnm-linux.zip", "ohmyzsh/snapshot.tar.gz", "offline/node.tar.xz",
  "offline/pnpm.tgz", "offline/native.tar.xz"].map(file => readFileSync(join("assets", file)));
const stage = mkdtempSync(resolve("dist", ".pack-"));
try {
  const files = new Map();
  for (const exe of executables) {
    const binary = readFileSync(join(target, "x86_64-pc-windows-gnu/release", exe));
    verifyExe(binary, exe, agent);
    for (const resource of resources) {
      if (!resource.length || binary.includes(resource) !== (exe === "wslctl-offline.exe")) {
        throw new Error(`Unexpected offline content in ${exe}`);
      }
    }
    files.set(exe, binary);
    writeFileSync(join(stage, exe), binary);
  }
  files.set("README.md", Buffer.from(note));
  writeFileSync(join(stage, "README.md"), note);
  writeFileSync(join(stage, "SHA256SUMS"), sums(files));
  const verified = readBundle(info, stage);
  for (const name of verified.keys()) renameSync(join(stage, name), join("dist", name));
  console.log(sums(files));
} finally {
  rmSync(stage, { recursive: true, force: true });
}
