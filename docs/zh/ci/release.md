# Windows 自动发布

**正式版和候选版都会自动生成 EXE。** GitHub、Gitee、CNB 各自收到 `main` 推送后，按提交中 `Cargo.toml` 的 `workspace.package.version` 构建。新版本通过检查后，流水线自动创建标签和**发行版（Releases）**，上传两个 EXE、ZIP 和校验清单。无需手动推送标签。内网 Gitea 仅保存源码。

## 自动递增 RC

每次克隆后，在仓库根目录配置一次。需安装 Git、Bash 和 awk。先运行 `git config --show-origin --get core.hooksPath` 并检查 `.git/hooks/`。若已有自定义钩子，先整合现有配置，避免覆盖。没有自定义钩子时执行下方命令。

~~~sh
git config --local core.hooksPath .githooks
~~~

先用 `git add` 暂存改动，再用 `git commit` 提交。钩子根据暂存内容决定是否递增。三个平台共用提交中的版本号。

- 修改 `crates/`、`assets/`、`catalog/`、`locales/`、`templates/`、`.cargo/` 或根目录的 `Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml` 会触发递增。
- 仅修改 GitHub 的 `.github/workflows/`、CNB 的 `.cnb.yml`、Gitee 的 `.workflow/`、`scripts/ci/` 下的构建脚本和资源、`.githooks/` 或 `scripts/release-version.sh` 也会触发递增。同一提交只递增一次。
- 仅修改文档、忽略规则、`crates/*/tests/` 或 `scripts/ci/` 下的 `*.test.mjs` 测试时保留原版本。重跑同一提交的流水线不会生成新版本。
- 钩子同步更新并暂存 `Cargo.toml`、`Cargo.lock` 和旧版本兼容名单 `crates/engine/src/compatible-releases.txt`。若这三个文件有未暂存的改动，或使用 `git commit <路径>` 部分提交，钩子会停止提交。
- 两条分支可能各自递增到相同的 RC。本地合并遇到这种情况时，钩子会暂存下一个 RC 并暂停合并。看到 `Updated the merge version` 后，用 `git diff --cached` 核对变更，再执行 `git commit` 完成合并。
- 合并前检查目标 `main` 的版本。网页提交、未启用钩子的克隆和并行分支可能重复使用已有版本号。需要补升时，在最新基线上执行 `bash scripts/release-version.sh rc`，审查并暂存上述三个文件和更新日志，再提交新 RC。已显式更新的版本不会再次递增。

## 发布正式版

1. 按[首次启用步骤](index.md)配置三个平台，确认候选版已通过[验收](../development/testing.md)。从已审核的 RC 提交创建发布分支，确保工作区干净。在仓库根目录运行以下命令，将候选版转为正式版。

~~~sh
bash scripts/release-version.sh stable
git diff
~~~

2. `stable` 和 `rc` 命令只修改上述三个版本文件。核对八个工作区包的版本、兼容名单、双语资源及迁移规则，更新 `CHANGELOG.md`。完成[隔离环境检查](build-environment.md)并取得授权后提交。

~~~sh
cargo metadata --locked --format-version 1 > /dev/null
git add Cargo.toml Cargo.lock crates/engine/src/compatible-releases.txt CHANGELOG.md
git diff --cached
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -1)
git commit -m "release: v$version"
~~~

3. 通过 PR 合并到 [GitHub](github.md) 的 `main`。PR 阶段仅验证构建。合并后核对正式标签 `vX.Y.Z` 和发行版，确认未标为预发布且四个附件齐全。合并可能改变提交 SHA，将合并后 GitHub `main` 的同一提交同步到 [CNB](cnb.md) 和 [Gitee](gitee.md)。
4. 等三站发布完成再推进 `main`。登记各站的标签、提交、发行地址和摘要。标签应指向同一提交，各站独立构建的文件摘要可能不同。

钩子只递增 RC 序号，正式版、alpha 和 beta 均需人工选择。开始下一轮开发时，显式设置新版本（如 `X.Y.Z-rc.1`），运行 `cargo metadata --format-version 1 > /dev/null` 同步锁文件，并重新审核兼容名单。

兼容名单用于识别格式兼容的已完成实例、Linux 助手标记和诊断快照。更改这些格式时，需同时审核兼容规则并补充迁移测试。未完成的安装任务仍按原有迁移条件检查。

## 流水线行为

- 运行测试、编译 Windows x64 程序、检查内嵌 Linux 助手，并将触发提交的完整 SHA 写入包内。此阶段失败不会创建标签。
- 遇到新版本，核对远端 `main` 最新提交，按本次提交 SHA 创建 `v<版本>`，回读标签确认无误后再创建发行版。
- 先上传两个程序和 ZIP，最后上传 `SHA256SUMS`。逐项回下载，与本次构建结果比对。日志应出现 `Verified 4 downloads`。
- 后续推送会按该站已发布的清单核验附件，确认完整后跳过写入。未完成的发行版只能用原提交和匹配的文件恢复，遇到冲突停止。日志末尾提供发行版链接。详见[中断后恢复](troubleshooting.md)。

## 下载校验

从同一个发行版下载 `wslctl.exe`、`wslctl-cli.exe`、`wslctl-<version>-windows-x64.zip` 和 `SHA256SUMS` 到空目录。ZIP 包含两个未签名程序、双语手册、MIT 许可证、第三方声明、fnm 对应源码及 `BUILD.txt`。

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-*-windows-x64.zip
unzip -p wslctl-*-windows-x64.zip BUILD.txt
~~~

核对包内版本和源码 SHA 与已批准的提交是否一致。按 [Windows 校验步骤](../guide/installation.md)再次检查解压后的程序。单独记录实机验收情况、构建结果和下载校验结果。
