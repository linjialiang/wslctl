# 流水线概览

Runner 是执行构建任务的机器。流水线配置指定触发条件、运行环境和执行命令。三个公网仓库各自使用 Linux 构建机生成 Windows x64 程序。

查看[自动递增 RC](release.md#自动递增-rc)和[发布正式版](release.md#发布正式版)的操作步骤。两种版本都会自动生成 EXE 下载附件。

| 仓库 | 配置方式 | 用途 |
| --- | --- | --- |
| Gitea | 关闭 Actions | 局域网保存源码和标签 |
| [GitHub](github.md) | `.github/workflows/` 内的 GitHub Actions | GitHub 发行版 |
| [Gitee](gitee.md) | `.workflow/` 内的 Gitee Go 流水线 | Gitee 发行版 |
| [CNB](cnb.md) | `.cnb.yml` 内的云原生构建 | CNB 发行版 |

## 准备仓库

1. 在内网 Gitea 仓库设置中，将默认分支设为 `main`。在首次推送前进入仓库功能或单元设置，取消勾选 **Actions** 并保存。Gitea 也能读取 `.github/workflows`，GitHub 工作流另有平台地址检查。[Gitea 工作流目录配置](https://docs.gitea.com/administration/config-cheat-sheet/)
2. 将三个公网仓库的默认分支设为 `main`，启用分支保护并要求审核工作流变更。允许发布身份和已授权维护者创建 `v*` 标签，禁止移动或删除已有标签。
3. 在首次推送前，按上表各站手册完成配置。迁移旧流水线时，清除平台编辑器中保留的标签触发规则。目标为 `main` 的 PR 仅校验构建。
4. 按[发布步骤](release.md)同步 PR 合并后 GitHub `main` 的提交。各站独立发布。只推送到 Gitea 不会同步到公网。

各站分别校验构建结果。下载 EXE 时请使用同一站点的校验清单。另见[构建环境](build-environment.md)和[故障排查](troubleshooting.md)。
