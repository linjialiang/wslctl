# 从源码构建

使用隔离的 x86-64 Linux 构建环境。先阅读仓库自述、[架构设计](architecture.md)、[安全规范](security.md)和[验收清单](testing.md)。每次任务开始前核对分支、工作区和用户授权。开发目标分支为 `main`。源码基线取自 WSL DevKit 的 `rust` 分支标签 `v3.0.0-alpha.26`，独立维护 Git 历史。

## 准备构建环境

使用锁定的 Rust 1.90.0 工具链、Clippy、rustfmt、MinGW-w64（含 windres）、LLVM（clang、llvm-ar、llvm-rc）、binutils、curl、GNU tar、gzip、xz、Node.js 24 和 pnpm 10.33.0。[构建环境](../ci/build-environment.md)列出了执行器准备及缓存方式。仅在获授权的构建环境中安装依赖。

~~~sh
rustup target add x86_64-unknown-linux-musl x86_64-pc-windows-gnu x86_64-pc-windows-msvc
node scripts/ci/setup/resources.mjs
~~~

在 Clippy、测试和编译前先准备资源。脚本检查内置源码和摘要文件，再将固定版本的 fnm 归档下载到 Git 忽略位置。已有上游 ZIP 时，可将 `WSLCTL_FNM_CACHE` 设为缓存文件的完整路径。离线缓存同样校验大小和摘要。

脚本还会准备内置的 Linux x64 Node.js、pnpm 和原生依赖。参阅[离线资源](../ci/build-environment.md#离线资源)，了解如何预置已核验的缓存。

## 构建三个程序

~~~sh
bash scripts/ci/build/windows.sh
node scripts/ci/package/bundle.mjs --local
~~~

构建脚本先编译面向 musl 的 `wslctl-agent`，核验静态 ELF 并将 `WSLCTL_AGENT` 设为该文件路径，再构建 Windows GNU 的两个图形程序和一个命令行程序。产物位于 `target/x86_64-pc-windows-gnu/release/` 或指定的 Cargo 目标目录。本地测试产物在 `dist/` 下，包括 `wslctl.exe`、`wslctl-offline.exe`、`wslctl-cli.exe`、`README.md` 与 `SHA256SUMS`，各站通过 [main 分支流水线](../ci/release.md)发布新版本。

## 维护手册

~~~sh
pnpm install --frozen-lockfile
pnpm docs:dev
~~~

开发服务器仅绑定本机回环地址。核对后关闭服务。运行 `pnpm docs:check` 和 `pnpm docs:build`，再通过 `pnpm docs:preview` 检查生成页面。新增页面前先阅读[翻译约定](i18n.md)。
