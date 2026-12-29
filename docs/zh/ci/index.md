# 流水线概览

Runner 是执行构建任务的机器。流水线配置指定触发条件、运行环境和执行命令。三个公网仓库各自使用 Linux 构建机生成 Windows x64 程序。

| 仓库 | 配置方式 | 用途 |
| --- | --- | --- |
| Gitea | 关闭 Actions | 局域网保存源码和标签 |
| [GitHub](github.md) | `.github/workflows/` 内的 GitHub Actions | GitHub 发行版 |
| [Gitee](gitee.md) | `.workflow/` 内的 Gitee Go 流水线 | Gitee 发行版 |
| [CNB](cnb.md) | `.cnb.yml` 内的云原生构建 | CNB 发行版 |

## 准备仓库

1. 在内网 Gitea 仓库设置中，将默认分支设为 `main`。在首次推送前进入仓库功能或单元设置，取消勾选 **Actions** 并保存。Gitea 也能读取 `.github/workflows`，GitHub 工作流另有平台地址检查。[Gitea 工作流目录配置](https://docs.gitea.com/administration/config-cheat-sheet/)
2. 由发布电脑的操作人员分别配置三个公网仓库。默认分支均为 `main`，将 `v*` 标签创建权限限制给版本维护者。
3. 将经过审查的源码推送到各站。按上表对应手册完成首次启用，并测试一次分支构建。三站在 `main` 更新或提交合入 `main` 的拉取请求时进行校验。
4. 由发布电脑将同一份经审查的源码提交和[版本标签](release.md)推送至各站。收到标签的平台独立执行发布流程。

各站分别校验构建结果。下载 ZIP 时请使用同一站点的校验清单。另见[构建环境](build-environment.md)和[故障排查](troubleshooting.md)。
