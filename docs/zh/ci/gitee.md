# Gitee Go

在目标仓库使用 **Gitee Go** 云端 `build@gcc` Linux 构建环境。流水线配置位于 `.workflow/`，发布通过 Gitee OpenAPI v5 完成。

## 首次启用

1. 进入目标仓库的 **Gitee Go / 流水线**，开通服务。根据提示完成账号验证并确认组织的剩余构建时长。选择已有配置或自定义配置。通过模板创建可能产生额外提交。[开通说明](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. 保护 `main`，在流水线编辑器中启用两份经过审核的配置。`.workflow/validate.yml` 只监听目标分支为 `main` 的 PR。`.workflow/release.yml` 只监听精确匹配 `main` 的推送。删除旧的标签筛选条件，停用重复的标签流水线。[触发规则](https://help.gitee.com/gitee-go/pipeline/trigger)
3. 由具有仓库访问权、`v*` 标签创建权和发行版写入权的维护者申请具备 `projects` 范围的令牌。将 `WSLCTL_GITEE_REPO` 设为完整的所有者和仓库路径，例如 `linjialiang/wslctl`。私密变量 `WSLCTL_GITEE_TOKEN` 只填写令牌，发布脚本会添加 `Bearer` 前缀。仅在发布流水线中通过 `ref_variable` 引用这两个变量。限制编辑流水线、手动运行和使用私密变量的权限，禁止给 PR 提供发布凭据。[流水线参数](https://help.gitee.com/gitee-go/pipeline/parameter)
4. 选用 GCC 10.3 的 x64 [云端编译任务](https://help.gitee.com/gitee-go/plugin/ci-build)。脚本会自动准备 [Rust 和其他工具](build-environment.md)。MSVC 资源编译兼容 Ubuntu 20.04 上不支持 `/no-preprocess` 的旧版 `llvm-rc`。为测试和交叉编译预留足够时长，并确认 ZIP 检查成功。

使用自有构建机时，将一次性 Linux x64 隔离主机加入 Gitee Go 主机组。在自定义任务中选择 `shell@agent`，绑定主机组，检出触发事件对应的提交并保留流水线参数。PR 执行 `bash scripts/ci/build/pipeline.sh validate gitee`，可信的 `main` 推送执行 `bash scripts/ci/build/pipeline.sh release gitee`。[主机组与脚本执行](https://help.gitee.com/gitee-go/plugin/shell)

## 发布与验证

把[已审核的提交](release.md)推送到 `main`。在 Gitee Go 中打开 **wslctl Windows release**，查看带有 `[gitee/release]` 前缀的日志。

1. 流水线检查两个变量是否已设置，准备 Linux 工具链并核对检出信息。`GITEE_COMMIT` 必须是与 `HEAD` 一致的完整提交 SHA。即使 `GITEE_REPO` 是显示名称，`origin` 仍须与配置的 Gitee 仓库匹配。由于 PR 的 `GITEE_BRANCH` 和 `GITEE_COMMIT` 可能指向目标分支和提交，发布脚本会额外检查并拒绝 PR。
2. 测试、Windows 交叉编译和 ZIP 校验均通过后，流水线才会进入 `Publish Windows release` 阶段。
3. 遇到新版本时，脚本核对远端 `main` 的最新提交，通过 [OpenAPI v5](https://gitee.com/api/v5/swagger_doc/repos) 分别发送 JSON 请求创建标签和发行版。`refs` 和 `target_commitish` 均使用完整提交 SHA。若标签尚未出现在列表中，脚本仅重试查询，确认标签指向正确的 SHA 后才创建发行版。
4. 脚本通过 `attach_files` 以 `multipart/form-data` 格式逐个上传附件，再下载并核对文件。看到 `Verified 4 downloads` 后，在 **Releases / 发行版** 检查两个 EXE、ZIP 和 `SHA256SUMS`。重复运行时，脚本会跳过已校验完整的发行版。参见[附件限额](https://help.gitee.com/repository/release/create)和[故障排查](troubleshooting.md)。

## 补发 v0.1.0-rc.1

此步骤仅适用于 Gitee 缺少这个历史版本的情况。后续版本仍由流水线自动发布。

1. 在同步后续版本前核对 [GitHub 原始发行版](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.1) 和 [Gitee 的 main](https://gitee.com/api/v5/repos/linjialiang/wslctl/branches/main)。原标签的提交、发行说明中的 `Source` 和 Gitee 的目标提交必须都是 `0a78d778f41d5fbd9e4f3fe43d40086227698989`。若分支已前移，停止并复核，禁止把旧版本标在新提交上。
2. 将 GitHub 该版本的两个 EXE、Windows x64 ZIP 和 `SHA256SUMS` 原样保存在独立的 `dist/gitee-rc1/` 目录。从仓库根目录执行以下检查。确认 `BUILD.txt` 中的版本和提交与上面一致。任何一项不符就停止。

~~~sh
(
  set -e
  cd dist/gitee-rc1
  echo 'fb59036e369e7b5ba76d49b3944a5c9579d8094616a05c679c5efb0159f48234  SHA256SUMS' | sha256sum -c -
  sha256sum -c SHA256SUMS
  unzip -tq wslctl-0.1.0-rc.1-windows-x64.zip
  unzip -p wslctl-0.1.0-rc.1-windows-x64.zip BUILD.txt
)
~~~

3. 获得补发授权后，先核对 Gitee 的[标签](https://gitee.com/linjialiang/wslctl/tags)和[发行版](https://gitee.com/linjialiang/wslctl/releases)。仅在标签缺失时按原提交创建并回读标签。若已有标签指向其他提交、发行说明不匹配或同名附件的内容不同，立即停止，保留原有内容。
4. 如缺少发行版，使用已核对的标签[创建预发布版本](https://help.gitee.com/repository/release/create)，保留原发行说明的 `Source` 行和完整校验清单。只补传缺失附件，最后传 `SHA256SUMS`。将四个附件重新下载到空目录并重复校验，确认标签仍指向原提交。
