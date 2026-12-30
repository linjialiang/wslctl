# 构建环境

使用干净的 Linux x86-64 执行节点。云端任务向 `bash scripts/ci/build/pipeline.sh` 传递模式和平台。该入口加载 `scripts/ci/setup/linux.sh`，在一次性的 Debian 或 Ubuntu 构建机上安装依赖。执行账号需要 root 或免密 sudo 安装系统包的权限。

## 构建依赖

- APT 安装 build-essential、Git、curl、CA 证书、pkg-config、fontconfig、中日韩字体、LLVM、Clang、MinGW-w64、windres、ZIP、unzip 和 XZ。
- Rustup 根据 `rust-toolchain.toml` 准备 Rust 1.90.0、Clippy 和 rustfmt。目标为 `x86_64-unknown-linux-musl`、`x86_64-pc-windows-gnu` 和 `x86_64-pc-windows-msvc`。
- 环境脚本校验 Linux Node.js 24.24.0 归档并安装 `package.json` 指定的 pnpm，依赖版本由 `pnpm-lock.yaml` 和 `Cargo.lock` 锁定。
- 缺少 rustup 时，云端脚本获取并核验固定版本的安装器。新节点需可访问系统软件源、Rust 发行站点和依赖仓库、Node.js、npm 及 GitHub Releases。

## 缓存与镜像

[Gitee Go](gitee.md#构建资源与下载) 默认优先从 rsproxy 获取 Rustup 和 Cargo 依赖，从 npmmirror 获取 Node.js 和 pnpm。每个源下载单个引导安装包限时 180 秒，Rustup 安装工具链和交叉编译目标限时 600 秒，Cargo 和 pnpm 预取依赖各限时 300 秒。默认镜像网络异常时重试官方源。显式指定源后，对应下载只使用指定源。

Gitee 在验证前按锁文件预取 Cargo 和 pnpm 依赖，构建时离线使用已选缓存。修改 `packageManager` 时，同步更新 `scripts/ci/setup/gitee-tools.sh` 中的 pnpm 版本和核验过的安装包 SHA-256。

需要可信镜像时，在节点环境设置 `RUSTUP_DIST_SERVER`、`RUSTUP_UPDATE_ROOT`、`WSLCTL_NODE_DIST`（Node 发行根地址）或 `npm_config_registry`。Cargo 源替换写入节点的 Cargo 配置。缓存 Cargo 下载的依赖和 pnpm 存储时，用平台、工具链和锁文件摘要区分缓存，发布任务和外部 PR 分开使用。

默认流程按 `catalog/base.json` 固定的版本从上游获取 Linux x64 fnm ZIP。无法访问 GitHub 的节点可将已核验的原始 ZIP 放在可信 HTTPS 镜像中，把 `WSLCTL_FNM_URL` 设为不带凭据和查询参数的完整文件地址。预置文件时将 `WSLCTL_FNM_CACHE` 指向其绝对路径。资源脚本校验长度和摘要，原子创建 Git 忽略的 `assets/fnm/fnm-linux.zip`，再核对对应源码和 Oh My Zsh 快照。缓存损坏会停止构建。

## 本地隔离检查

在已具备依赖的隔离构建机上，从仓库根目录执行以下命令。生成的包会标注为本地工作区构建。

~~~sh
node scripts/ci/setup/resources.mjs
bash scripts/ci/build/validate.sh
node scripts/ci/package/bundle.mjs --local
~~~

完整检查覆盖发布模拟、Rust 检查、文档检查和 Windows 构建。只需编译时使用 `bash scripts/ci/build/windows.sh`。脚本先编译 Linux 静态程序，再通过 `WSLCTL_AGENT` 将其绝对路径传给 Cargo。打包脚本检查 PE 架构、两个子系统、内嵌程序、ZIP 内容及 SHA-256 清单。产物位于 `dist/`。详见[版本发布流程](release.md)。
