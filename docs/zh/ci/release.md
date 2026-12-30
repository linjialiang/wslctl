# Windows 自动发布

每个公网仓库收到自己的 `main` 推送后独立构建和发布。Git 标签标记源码提交，对应的**发行版（Releases）**提供 EXE 下载。流水线自动创建两者，无需单独推送标签。

## 准备版本

1. 按[首次启用步骤](index.md)配置三个平台。核对更新日志、双语资源、迁移规则及[验收记录](../development/testing.md)。首个候选版为 `0.1.0-rc.1`。
2. 修改 `Cargo.toml` 的 `workspace.package.version`。执行 `cargo metadata --format-version 1 > /dev/null`，核对 `Cargo.lock` 中八个工作区包的版本。预发布可选 `0.1.0-alpha.1`、`0.1.0-beta.1` 或 `0.1.0-rc.1`。验收通过后，将版本改为 `0.1.0` 即可另发正式版。
3. 完成[隔离环境检查](build-environment.md)。取得授权后，通过 PR 合并到 [GitHub](github.md) 的 `main` 并核验发行版。合并可能改变提交 SHA。由发布电脑将合并后 GitHub `main` 的同一提交同步到 [CNB](cnb.md) 和 [Gitee](gitee.md)。请等三站都完成，再继续推送新提交。
4. 分别检查构建记录与**发行版**，登记标签、提交、发行地址和文件摘要。确认三站的 `v0.1.0-rc.1` 都指向同一提交。各站独立构建，文件摘要可能不同。

## 流水线行为

- 运行测试、编译 Windows x64 程序、检查内嵌 Linux 助手，并将触发提交的完整 SHA 写入包内。此阶段失败不会创建标签。
- 遇到新版本，核对远端 `main` 最新提交，按本次提交 SHA 创建 `v<版本>`，回读标签确认无误后再创建发行版。
- 先上传两个程序和 ZIP，最后上传 `SHA256SUMS`。逐项回下载，与本次构建结果比对。日志应出现 `Verified 4 downloads`。
- 后续推送会按该站已发布的清单核验附件，确认完整后跳过写入。未完成的发行版只能用原提交和匹配的文件恢复，遇到冲突停止。日志末尾提供发行版链接。详见[中断后恢复](troubleshooting.md)。

## 下载校验

从同一个发行版下载 `wslctl.exe`、`wslctl-cli.exe`、`wslctl-0.1.0-rc.1-windows-x64.zip` 和 `SHA256SUMS` 到空目录。ZIP 包含两个未签名程序、双语手册、MIT 许可证、第三方声明、fnm 对应源码及 `BUILD.txt`。

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-0.1.0-rc.1-windows-x64.zip
unzip -p wslctl-0.1.0-rc.1-windows-x64.zip BUILD.txt
~~~

核对包内版本和源码 SHA 与已批准的提交是否一致。按 [Windows 校验步骤](../guide/installation.md)再次检查解压后的程序。单独记录实机验收情况、构建结果和下载校验结果。
