# Gitee Go

在目标仓库使用 **Gitee Go** 云端 `build@gcc` Linux 构建环境。流水线配置位于 `.workflow/`，发布通过 Gitee OpenAPI v5 完成。

## 首次启用

1. 进入目标仓库的 **Gitee Go / 流水线**，开通服务。根据提示完成账号验证并确认组织的剩余构建时长。选择已有配置或自定义配置。通过模板创建可能产生额外提交。[开通说明](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. 保护 `main`，在流水线编辑器中启用两份经过审核的配置。`.workflow/validate.yml` 只监听目标分支为 `main` 的 PR。`.workflow/release.yml` 只监听精确匹配 `main` 的推送。删除旧的标签筛选条件，停用重复的标签流水线。[触发规则](https://help.gitee.com/gitee-go/pipeline/trigger)
3. 由具有仓库访问权、`v*` 标签创建权和发行版写入权的维护者申请具备 `projects` 范围的令牌。将 `WSLCTL_GITEE_REPO` 设为完整的所有者和仓库路径，例如 `linjialiang/wslctl`。将令牌保存为私密变量 `WSLCTL_GITEE_TOKEN`。仅在发布流水线中通过 `ref_variable` 引用这两个变量。限制编辑流水线、手动运行和使用私密变量的权限，禁止给 PR 提供发布凭据。[流水线参数](https://help.gitee.com/gitee-go/pipeline/parameter)
4. 选用 GCC 10.3 的 x64 [云端编译任务](https://help.gitee.com/gitee-go/plugin/ci-build)。脚本会自动准备 [Rust 和其他工具](build-environment.md)。MSVC 资源编译兼容 Ubuntu 20.04 上不支持 `/no-preprocess` 的旧版 `llvm-rc`。为测试和交叉编译预留足够时长，并确认 ZIP 检查成功。

使用自有构建机时，将一次性 Linux x64 隔离主机加入 Gitee Go 主机组。在自定义任务中选择 `shell@agent`，绑定主机组，检出触发事件对应的提交并保留流水线参数。PR 执行 `bash scripts/ci/build/pipeline.sh validate gitee`，可信的 `main` 推送执行 `bash scripts/ci/build/pipeline.sh release gitee`。[主机组与脚本执行](https://help.gitee.com/gitee-go/plugin/shell)

## 发布与验证

把[已审核的提交](release.md)推送到 `main`。发布预检会核对私密变量和仓库身份。若 `GITEE_REPO` 是显示名称，检出仓库的 `origin` 必须指向 `WSLCTL_GITEE_REPO` 指定的 Gitee 所有者和仓库路径。不要在日志中输出凭据或原始远程地址。由于 PR 的 `GITEE_BRANCH` 和 `GITEE_COMMIT` 也可能指向目标分支和提交，脚本会额外检查 PR 参数。

遇到新版本时，脚本按提交创建并回读标签，创建发行版，通过 `attach_files` 上传并回下载校验。进入 **Releases / 发行版** 检查四个下载文件。关注仓库[附件限额](https://help.gitee.com/repository/release/create)。参见 [OpenAPI v5](https://gitee.com/api/v5/swagger) 和[故障排查](troubleshooting.md)。
