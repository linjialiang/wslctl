# GitHub Actions

使用仓库管理员账号启用工作流。默认使用 GitHub 托管的 Ubuntu 24.04 x64 运行器。

## 开通与检查

1. 进入 **Settings → Actions → General**，允许 GitHub 官方的 `actions/checkout`、`actions/setup-node`、`actions/upload-artifact` 和 `actions/download-artifact`。工作流已固定各操作的提交。组织令牌策略需要允许发布任务使用 `contents: write`。[Actions 设置](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)
2. 首次推送前，在仓库设置中为 `main` 启用分支保护规则或规则集，要求审核变更，并允许发布任务创建 `v*` 标签。流水线会检查 [`github.ref_protected`](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#github-context)。若未开启保护，工作流会保留构建产物并在发布前停止。
3. 节点自动执行 [Linux 环境准备](build-environment.md)。任务排队时检查剩余构建时长和磁盘。需要专用资源时，在 **Settings → Actions → Runners → New self-hosted runner** 按页面说明注册隔离的一次性 Linux x64 节点，并将 `runs-on` 改为对应标签。自建发布节点另需提供 `gh` 和 unzip。[运行器说明](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## 发布

1. 把已批准的[版本提交](release.md)推送到 `main`。在 **Actions → Windows release** 中查看 **build**。该只读任务完成全部检查，将四个文件保存为 `windows-x64`，保留七天。**Validate Windows build** 仅用于 PR 和手动 **Run workflow** 校验。
2. 只有 **publish** 使用带写权限的内置 `GITHUB_TOKEN`。它通过 Git 引用 API 创建标签，用 `gh release create --verify-tag --draft` 建立草稿，逐个上传和回下载校验后公开发行版。由于[内置令牌发起的推送](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow)不会触发另一个推送工作流，打标签和发布在同一次工作流中完成。
3. 在 **Releases** 核对标签并下载四个附件。发布失败时可在保留期内选择 **Re-run failed jobs** 复用同一批构建产物。遇到冲突先按[故障排查](troubleshooting.md)核对。
