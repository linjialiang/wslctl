# 构建环境

使用干净的 Linux x86-64 执行节点。云端任务向 `bash scripts/ci/build/pipeline.sh` 传递模式和平台。该入口加载 `scripts/ci/setup/linux.sh`，在一次性的 Debian 或 Ubuntu 构建机上安装依赖。执行账号需要 root 或免密 sudo 安装系统包的权限。

## 构建依赖

- APT 安装 build-essential、Git、curl、CA 证书、pkg-config、fontconfig、中日韩字体、LLVM、Clang、MinGW-w64、windres、ZIP、unzip 和 XZ。
- Rustup 根据 `rust-toolchain.toml` 准备 Rust 1.90.0、Clippy 和 rustfmt。目标为 `x86_64-unknown-linux-musl`、`x86_64-pc-windows-gnu` 和 `x86_64-pc-windows-msvc`。
- 环境脚本校验 Linux Node.js 24.24.0 归档并安装 `package.json` 指定的 pnpm，依赖版本由 `pnpm-lock.yaml` 和 `Cargo.lock` 锁定。
- 缺少 rustup 时，云端脚本获取并核验固定版本的安装器。新节点需可访问系统软件源、Rust 发行站点和依赖仓库、Node.js 及 npm。

## 缓存与镜像

[Gitee Go](gitee.md#构建资源与下载) 遇到网络故障或超时时，按下表顺序切换来源。显式指定源后，对应下载只使用指定源。完整性、TLS 证书或锁文件校验失败时停止构建。GitHub、CNB 的默认构建配置和应用运行时的镜像选择保持不变。

| 资源 | 默认顺序 | 每个源的时限 | 自定义配置 |
| --- | --- | --- | --- |
| Rustup 安装器 | rsproxy → 腾讯云 → Rust 官方源 | 180 秒 | `RUSTUP_UPDATE_ROOT` |
| Rust 工具链及交叉编译目标 | rsproxy → 腾讯云 → Rust 官方源 | 600 秒 | `RUSTUP_DIST_SERVER` |
| Cargo 稀疏索引和依赖包 | rsproxy → 中科大 → crates.io | 300 秒 | Cargo 源配置 |
| Node.js 发行包（含 npm） | npmmirror → 腾讯云 → Node.js 官方源 | 180 秒 | `WSLCTL_NODE_DIST` |
| pnpm 安装包 | npmmirror → 腾讯云 → npm 官方源 | 180 秒 | `npm_config_registry` 或 `NPM_CONFIG_REGISTRY` |
| 文档依赖 | npmmirror → 腾讯云 → npm 官方源 | 300 秒 | `npm_config_registry` 或 `NPM_CONFIG_REGISTRY` |

`Cargo.lock` 中的 `registry+https://github.com/rust-lang/crates.io-index` 用于标识 crates.io。Cargo 的源替换机制允许构建节点从镜像获取相同的锁定依赖，无需修改锁文件。

预取依赖后，Gitee 设置 `CARGO_NET_OFFLINE=true`，并执行 `pnpm install --frozen-lockfile --offline --ignore-scripts`。构建期间禁用 npm 审计和更新提示。修改 `packageManager` 时，同步更新 `scripts/ci/setup/gitee-tools.sh` 中的 pnpm 版本和核验过的安装包 SHA-256。

缓存 Cargo 下载的依赖和 pnpm 存储时，用平台、工具链和锁文件摘要区分缓存，发布任务和外部 PR 分开使用。

## fnm 归档

资源脚本会先校验并复用 `assets/fnm/fnm-linux.zip`。若这个被 Git 忽略的构建文件不存在，脚本按以下顺序选择首个适用来源。

1. `WSLCTL_FNM_CACHE` 指定的预置原始 ZIP 绝对路径。
2. `WSLCTL_FNM_URL` 指定的可信 HTTPS 镜像完整文件地址，不能包含凭据、查询参数或片段。
3. Gitee Go 读取检出目录中的 `scripts/ci/vendor/fnm-v1.39.0-linux-x64.zip`。GitHub、CNB 和普通本地构建从 GitHub Releases 下载固定版本的 Linux x64 原始 ZIP。

资源脚本核对文件大小（3,360,953 字节）和 `catalog/base.json` 中的 SHA-256，校验通过后原子创建构建文件。脚本还会核验对应源码归档和 Oh My Zsh 快照。选定的本地文件缺失或损坏时，构建停止，不再切换来源。

升级 fnm 时，对照上游发行信息核验 Linux x64 原始 ZIP，以新版本号命名并通过普通 Git 提交到 `scripts/ci/vendor/`。同步更新清单版本及摘要、资源脚本中的 ZIP 大小及源码摘要、`assets/fnm/` 中的对应源码和许可证，以及相关测试。

## 离线资源

运行 `node scripts/ci/setup/resources.mjs`，准备 Debian x64 离线安装所需的资源。文档构建工具和程序内置的运行时分别锁定版本。

- 脚本先核验 `assets/offline/` 下的现有资源。可将 `WSLCTL_RUNTIME_CACHE` 指向预先保存完整原包的目录，文件名为 `node.tar.xz`、`pnpm.tgz` 和 `native.tgz`。后两者分别来自 pnpm 和同版本的 `@pnpm/exe.linux-x64`。显式缓存不完整时停止构建。
- 缺少本地输入且未配置缓存时，Gitee 依次尝试 npmmirror、腾讯和上游。其他环境直接使用 Node.js 和 npm 官方源。构建检查包大小、Node.js SHA-256 和两个 npm 包的 SHA-512 SRI，再将原生依赖按 `xz -6 -T1` 重新压缩并校验输出摘要。版本更新时同步复核 `catalog/base.json`、资源脚本的预期大小、许可文件和测试。
- 仅 `wslctl-offline.exe` 包含四种开发软件。微软 WSL 安装包单独下载。准备发行版时运行 `node scripts/ci/setup/wsl.mjs`，复核 `catalog/wsl.json` 中三个原包的地址、大小和摘要及新版本的内部包结构。流水线按已提交的清单生成下载说明。

## 本地隔离检查

在已具备依赖的隔离构建机上，从仓库根目录执行以下命令。生成的包会标注为本地工作区构建。

~~~sh
node scripts/ci/setup/resources.mjs
bash scripts/ci/build/validate.sh
node scripts/ci/package/bundle.mjs --local
~~~

完整检查覆盖发布模拟、Rust 检查、文档检查和 Windows 构建。只需编译时使用 `bash scripts/ci/build/windows.sh`。脚本先编译 Linux 静态程序，再通过 `WSLCTL_AGENT` 将其绝对路径传给 Cargo。打包脚本检查 PE 架构、两个子系统、共享助手、离线资源隔离、生成的 README 及 SHA-256 清单。产物位于 `dist/`。详见[版本发布流程](release.md)。
