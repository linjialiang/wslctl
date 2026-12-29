# CNB 云原生构建

CNB 从事件对应的源码版本加载 `.cnb.yml`。默认使用托管 Linux x64 构建节点和 `ubuntu:24.04` 镜像。

## 首次启用

1. 在目标组织进入 **组织设置 → 云原生构建**，允许当前仓库构建，检查可用 CPU 和构建额度。授予维护者推送受保护版本标签和发布版本的权限。[构建事件规则](https://docs.cnb.cool/zh/build/trigger-rule.html)
2. 推送包含 `.cnb.yml` 的已审查 `main` 分支。在仓库构建历史中打开 `push` 记录，检查节点架构、镜像拉取、[工具链准备](build-environment.md)、Rust 测试、文档构建和 ZIP 校验。目标分支为 `main` 的 PR 运行相同检查。
3. 需要专用资源时，由根组织管理员进入 **组织设置 → 构建节点 → 新增 Runner**。指定独立标签，按照 **连接指引** 将隔离的 Linux x64 节点接入并确认在线。使用 `runner.namespace` 和 `runner.tags` 选取节点。自建节点可能直接在主机上运行命令，应使用一次性构建机。[CNB 构建节点](https://docs.cnb.cool/zh/build/build-node.html)
4. 可信标签任务使用平台提供的临时 `CNB_TOKEN`。检查其仓库代码读取权限（至少 `repo-code:r`）和版本读写权限（`repo-release:rw`）。平台自动注入 `CNB_REPO_SLUG`、`CNB_BRANCH` 及 `CNB_COMMIT`。[环境变量和访问权限](https://docs.cnb.cool/zh/build/build-in-env.html)

## 发布与验证

推送已批准的[版本标签](release.md)。打开 `v*` 对应的 `tag_push` 记录并核对提交。脚本核验标签后，查询或创建发行版，为缺失的附件逐项申请上传地址。`overwrite` 设为 false，`ttl` 设为 0 表示永久保留。上传后调用确认接口，再逐个回下载对比。在版本页核对四个附件。日志和报告应仅记录脱敏信息。[CNB OpenAPI](https://api.cnb.cool/swagger.json) · [故障排查](troubleshooting.md)
