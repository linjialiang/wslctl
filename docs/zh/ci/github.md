# GitHub Actions

使用仓库管理员账号启用工作流。默认使用 GitHub 托管的 Ubuntu 24.04 x64 运行器。

## 开通与检查

1. 进入 **Settings → Actions → General**，允许 GitHub 官方的 `actions/checkout`、`actions/setup-node`、`actions/upload-artifact` 和 `actions/download-artifact`。工作流已固定各操作的提交。组织令牌策略需要允许发布任务使用 `contents: write`。[Actions 设置](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)
2. 推送已审查的 `main`。进入 **Actions → Validate Windows build**，核对 `.github/workflows/validate.yml`。打开运行记录，选择 **validate** 查看工具链、测试、文档及 Windows 打包日志。也可以在 `main` 使用 **Run workflow** 重新检查。
3. 节点自动执行 [Linux 环境准备](build-environment.md)。任务排队时检查剩余构建时长和磁盘。需要专用资源时，在 **Settings → Actions → Runners → New self-hosted runner** 按页面说明注册隔离的一次性 Linux x64 节点，并将 `runs-on` 改为对应标签。自建发布节点另需提供 `gh` 和 unzip。[运行器说明](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## 发布

1. 推送经过批准的[版本标签](release.md)。`.github/workflows/release.yml` 中的 **Windows release** 以只读权限检出标签、检查和构建，并将 `windows-x64` 中间产物保留七天。
2. 仅 **publish** 任务通过 `GH_TOKEN` 获得具有写入权限的 `GITHUB_TOKEN`。该步骤使用 `gh release create --verify-tag --draft` 建立草稿，逐个上传并回下载校验，然后公开发行版。[GitHub CLI 发行命令](https://cli.github.com/manual/gh_release_create)
3. 在 **Releases** 核对标签并下载四个附件。发布失败时可在保留期内选择 **Re-run failed jobs** 复用同一批构建产物。遇到冲突先按[故障排查](troubleshooting.md)核对。
