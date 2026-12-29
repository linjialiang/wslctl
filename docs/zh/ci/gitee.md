# Gitee Go

在目标仓库使用 **Gitee Go** 云端 `build@gcc` Linux 构建环境。流水线配置位于 `.workflow/`，发布通过 Gitee OpenAPI v5 完成。

## 首次启用

1. 进入目标仓库的 **Gitee Go / 流水线**，开通服务。根据提示完成账号验证并确认组织的剩余构建时长。选择已有配置或自定义配置。通过模板创建可能产生额外提交。[开通说明](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. 在已审查的默认分支上启用 `.workflow/validate.yml` 和 `.workflow/release.yml`，分别在编辑器核对。第一条监听 `main` 推送及合入该分支的 PR，第二条监听前缀为 `v` 的标签推送。确认发布触发条件中没有分支筛选。[触发规则](https://help.gitee.com/gitee-go/pipeline/trigger)
3. 由有权发布版本的维护者在个人设置中创建具有仓库访问权和 `projects` 范围的私人令牌。在仓库流水线的通用变量中，将 `WSLCTL_GITEE_REPO` 设置为完整的命名空间和项目路径，例如 `team/wslctl`。将令牌保存为私密变量 `WSLCTL_GITEE_TOKEN`。仅在发布流水线通过 `ref_variable` 引用这两个变量。限制编辑流水线、推送标签和使用私密变量运行任务的权限。[流水线参数](https://help.gitee.com/gitee-go/pipeline/parameter)
4. 选用 GCC 10.3 的 x64 云端编译任务。脚本会自动准备 [Rust 和其他工具](build-environment.md)。为测试和交叉编译预留足够时长。在运行记录中打开校验步骤，确认 ZIP 检查成功。[云端编译插件](https://help.gitee.com/gitee-go/plugin/ci-build)

自有构建机可以使用隔离的 Linux x64 临时主机。将其加入 Gitee Go 主机组，在自定义任务中选择 `shell@agent`、绑定主机组并安排检出本次事件提交的干净源码。保留流水线参数。在检出目录执行 `bash scripts/ci/build/pipeline.sh validate gitee`，已批准的标签执行 `bash scripts/ci/build/pipeline.sh release gitee`。[主机组与脚本执行](https://help.gitee.com/gitee-go/plugin/shell)

## 发布与验证

推送批准的[版本标签](release.md)。核对 `GITEE_COMMIT` 与检出的提交。脚本先在仓库标签列表核验版本和提交，再查询或创建发行版，通过 `attach_files` 上传并回下载附件。进入目标仓库的 **Releases / 发行版** 查看结果。HTTP 403 时检查维护者权限、令牌范围与附件限制。参见 [OpenAPI v5](https://gitee.com/api/v5/swagger) 和[故障排查](troubleshooting.md)。
