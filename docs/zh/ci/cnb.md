# CNB 云原生构建

CNB 从事件对应的源码版本加载 `.cnb.yml`。默认使用托管 Linux x64 构建节点和 `ubuntu:24.04` 镜像。

## 首次启用

1. 在目标组织进入 **组织设置 → 云原生构建**，允许当前仓库构建，检查可用 CPU 和构建额度。保护 `main` 分支，允许可信的发布身份创建版本标签和发行版。[构建事件规则](https://docs.cnb.cool/zh/build/trigger-rule.html)
2. 推送包含 `.cnb.yml` 的已审查 `main` 分支。在仓库构建历史中打开 `push` 记录，检查节点架构、镜像拉取、[工具链准备](build-environment.md)、Rust 测试、文档构建和 ZIP 校验。目标分支为 `main` 的 PR 运行相同检查。
3. 需要专用资源时，由根组织管理员进入 **组织设置 → 构建节点 → 新增 Runner**。指定独立标签，按照 **连接指引** 将隔离的 Linux x64 节点接入并确认在线。使用 `runner.namespace` 和 `runner.tags` 选取节点。自建节点可能直接在主机上运行命令，应使用一次性构建机。[CNB 构建节点](https://docs.cnb.cool/zh/build/build-node.html)
4. 可信的 `main` 推送使用平台提供的临时 `CNB_TOKEN`。构建脚本会在编译前移除该变量及其别名 `TWINE_PASSWORD`。检查其仓库代码读取权限（至少 `repo-code:r`）和版本读写权限（`repo-release:rw`）。平台自动注入 `CNB_REPO_SLUG`、`CNB_BRANCH` 及 `CNB_COMMIT`。[环境变量和访问权限](https://docs.cnb.cool/zh/build/build-in-env.html)

## 发布与验证

将[已批准的提交](release.md)推送到 `main`。核对 `CNB_EVENT=push`、`CNB_BRANCH=main` 和完整的 `CNB_COMMIT`。同一次构建创建并核验版本标签，随后发布发行版。停用独立的 `tag_push` 任务。

发布脚本向 [CNB API](https://api.cnb.cool/swagger.json) 发送 `Accept: application/vnd.cnb.api+json`，包括下载的首次请求。JSON 请求体使用 `Content-Type: application/json`。脚本为每个缺失的附件申请签名上传地址，设置 `overwrite=false` 禁止覆盖，设置 `ttl=0` 永久保留，上传后调用 CNB 确认接口。向签名地址上传或跟随下载重定向时均不传递 CNB 凭据。

脚本会逐个回下载并比对四个附件。请在版本页核对，勿在[故障报告](troubleshooting.md)中记录签名地址。
