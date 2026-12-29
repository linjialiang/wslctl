# 版本发布流程

## 准备版本

1. 版本可采用 `0.1.0`、`0.1.0-alpha.1`、`0.1.0-beta.1` 或 `0.1.0-rc.1`。更新 `Cargo.toml` 中的 `workspace.package.version`，同步刷新 `Cargo.lock` 中的工作区包版本。核对更新日志、双语资源、迁移规则及[验收记录](../development/testing.md)。
2. 完成一次[隔离环境干净构建](build-environment.md)。取得对应授权后再提交和推送。版本库保留代码、文档、清单、原始资源和 CI 配置，构建产物生成在已忽略的 `dist/`。
3. 审查完成后，由发布电脑将同一个 `main` 提交及对应标签（例如 `v0.1.0`）推送到已配置的 [GitHub](github.md)、[Gitee](gitee.md) 及 [CNB](cnb.md) 仓库。普通分支任务执行构建校验，`v*` 标签触发发布。标签去掉前缀 `v` 后必须与 Cargo 版本完全一致。
4. 分别查看各站构建任务和公开发行页。Alpha、Beta、RC 分别标记为预发布。记录版本标签、源码提交、平台、工具链及各附件摘要。

## 下载校验

示例版本有 `wslctl.exe`、`wslctl-cli.exe`、`wslctl-0.1.0-windows-x64.zip` 和 `SHA256SUMS`。ZIP 含两个程序、双语 Markdown 手册、`BUILD.txt`、第三方声明与 fnm 对应源码。当前 Windows 程序未签名。

从同一个发行页将四个文件下载到空目录，在 Linux 终端运行以下命令。

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-0.1.0-windows-x64.zip
unzip -p wslctl-0.1.0-windows-x64.zip BUILD.txt
~~~

核对源码提交和版本标签，再对解压后的两个程序核验摘要。参见 [Windows 校验方法](../guide/installation.md)。分别记录交叉编译、云端下载校验和 Windows 实机验收结果。[异常处理](troubleshooting.md)
