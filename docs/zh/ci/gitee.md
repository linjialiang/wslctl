# Gitee Go

在目标仓库使用 **Gitee Go** 云端 `build@gcc` Linux 构建环境。流水线配置位于 `.workflow/`，发布通过 Gitee OpenAPI v5 完成。

## 首次启用

1. 进入目标仓库的 **Gitee Go / 流水线**，开通服务。根据提示完成账号验证并确认组织的剩余构建时长。选择已有配置或自定义配置。通过模板创建可能产生额外提交。[开通说明](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. 保护 `main`，在流水线编辑器中启用两份经过审核的配置。`.workflow/validate.yml` 只监听目标分支为 `main` 的 PR。`.workflow/release.yml` 只监听精确匹配 `main` 的推送。删除旧的标签筛选条件，停用重复的标签流水线。[触发规则](https://help.gitee.com/gitee-go/pipeline/trigger)
3. 立即吊销曾在 YAML 或日志中暴露的令牌。由有权在该仓库创建 `v*` 标签和发行版的维护者申请具备 `projects` 范围的新令牌。
4. 在 Gitee Go 中将 `WSLCTL_GITEE_TOKEN` 设为加密的通用变量，只填写令牌原值，发布脚本会添加 `Bearer` 前缀。仅发布流水线通过 `ref_variable` 引用这一个变量。删除流水线内的同名变量，禁止将令牌写入 YAML。仅允许可信维护者编辑流水线、手动运行和使用密钥，禁止给 PR 提供发布凭据。[流水线参数](https://help.gitee.com/gitee-go/pipeline/parameter)
5. `.workflow/release.yml` 中的 `variables.WSLCTL_GITEE_REPO` 是 `TEXT` 变量，默认值为 `linjialiang/wslctl`。使用派生仓库时，将默认值改为准确的 `所有者/仓库路径`，无需再建通用变量。
6. 选用 GCC 10.3 的 x64 [云端编译任务](https://help.gitee.com/gitee-go/plugin/ci-build)。脚本会自动准备 [Rust 和其他工具](build-environment.md)。MSVC 资源编译兼容 Ubuntu 20.04 上不支持 `/no-preprocess` 的旧版 `llvm-rc`。为测试和交叉编译预留足够时长，并确认 ZIP 检查成功。

## 构建资源与下载

PR 验证和发布流水线的 `build@gcc` 任务均默认申请 **2C4G**。两份 YAML 都在任务的 `strategy.resource` 下设置 `cpu: "2"` 和 `memory: "4"`。下次运行时，分别在两条流水线的容器日志开头核对 `cpu: 2, memory: 4Gi`。按核分计费的 2C4G 任务每分钟消耗 2 核分。[Gitee Go 资源设置与计费规则](https://help.gitee.com/enterprise/pipeline/billing/)

两条流水线的[任务超时](https://help.gitee.com/gitee-go/pipeline/advantage-options)均为 120 分钟，包含下载、编译和测试。Gitee 默认使用 `CARGO_BUILD_JOBS=1` 降低峰值内存占用，此值仅控制 Cargo 编译并发数。准备环境时，`[gitee] Container quota` 会显示可读取的 cgroup 配额。任一配额低于申请值时，脚本会发出警告并继续构建。

- Gitee 的 Ubuntu 节点和自建 Debian 节点使用 APT 时，只要中科大镜像探测成功，就优先使用该镜像。备用源清华和阿里云按实测速度排序，优先尝试探测成功的源。若所有探测均失败，则依次尝试中科大、清华、阿里云。
- 节点通过 `apt-helper` 并行下载三个镜像上当前发行版的 `InRelease` 文件测速。缺少该工具时用 curl 请求 amd64 `Packages.xz` 索引的前 256 KiB。每个探测最多 10 秒。
- APT 使用临时源配置，Ubuntu 启用 `main` 和 `universe`，Debian 启用 `main`。两者均保留发行版归档签名验证、常规更新和安全更新。每个源更新索引限时 180 秒，预下载软件包限时 420 秒。网络故障或超时时切换源，校验失败或包管理器锁冲突时停止。实际安装不受这两项限时约束，安装出错立即停止。
- 工具链下载和依赖预取遵循 [Gitee 镜像顺序](build-environment.md#缓存与镜像)。预取成功后，Cargo 和 pnpm 离线使用已下载的依赖。
- PR 验证和发布任务默认从检出目录离线读取并校验 [fnm 归档](build-environment.md#fnm-归档)和 Oh My Zsh 快照。使用仓库内的 fnm 时无需设置 `WSLCTL_FNM_CACHE` 和 `WSLCTL_FNM_URL`。准备其他依赖仍需联网。

若多个镜像持续缓慢，可在一次性 Linux x64 隔离主机上预装依赖并将其加入 Gitee Go 主机组。在自定义任务中选择 `shell@agent`，绑定主机组，检出触发事件对应的提交并保留流水线参数。PR 执行 `bash scripts/ci/build/pipeline.sh validate gitee`，可信的 `main` 推送执行 `bash scripts/ci/build/pipeline.sh release gitee`。使用相互隔离的节点，两种任务均会运行环境准备脚本。[主机组与脚本执行](https://help.gitee.com/gitee-go/plugin/shell)

## 发布与验证

如 Gitee 缺少 `v0.1.0-rc.2`，请[先补发该版本](#补发历史预发布版本)。发布新版本时，把[已审核的提交](release.md)推送到 `main`。在 Gitee Go 中打开 **wslctl Windows release**，查看带有 `[gitee/release]` 前缀的日志。

1. 流水线检查两个变量是否已设置，准备 Linux 工具链并核对检出信息。`GITEE_COMMIT` 必须是与 `HEAD` 一致的完整提交 SHA。即使 `GITEE_REPO` 是显示名称，`origin` 仍须与配置的 Gitee 仓库匹配。由于 PR 的 `GITEE_BRANCH` 和 `GITEE_COMMIT` 可能指向目标分支和提交，发布脚本会额外检查并拒绝 PR。
2. 测试、Windows 交叉编译和 ZIP 校验均通过后，流水线才会进入 `Publish Windows release` 阶段。
3. 遇到新版本时，脚本核对远端 `main` 的最新提交，通过 [OpenAPI v5](https://gitee.com/api/v5/swagger_doc/repos) 分别发送 JSON 请求创建标签和发行版。`refs` 和 `target_commitish` 均使用完整提交 SHA。若标签尚未出现在列表中，脚本仅重试查询，确认标签指向正确的 SHA 后才创建发行版。
4. 脚本通过 `attach_files` 以 `multipart/form-data` 格式逐个上传附件，再下载并核对文件。看到 `Verified 4 downloads` 后，在 **Releases / 发行版** 检查两个 EXE、ZIP 和 `SHA256SUMS`。重复运行时，脚本会跳过已校验完整的发行版。参见[附件限额](https://help.gitee.com/repository/release/create)和[故障排查](troubleshooting.md)。

## 补发历史预发布版本

Gitee 的 `main` 已越过这两个版本的原始提交。如缺少 `v0.1.0-rc.2`，请先暂停发布触发器，待原标签和附件补齐后再同步代码或重新运行发布流水线。禁止将历史版本标在最新提交上。

| GitHub 原始发行版 | 原始提交 | 本地目录 |
| --- | --- | --- |
| [v0.1.0-rc.1](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.1) | `0a78d778f41d5fbd9e4f3fe43d40086227698989` | `dist/gitee-rc1/` |
| [v0.1.0-rc.2](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.2) | `6a85152e7f97bed9009de07435b880b6e705a3e1` | `dist/gitee-rc2/` |

1. 核对 GitHub 标签和发行说明中的 `Source`，确认两者均与表中的完整提交 SHA 一致，且 Gitee 仓库已有该提交。任何一项不符就停止。
2. 将 GitHub 该版本的两个 EXE、Windows x64 ZIP 和 `SHA256SUMS` 原样保存到对应目录。从仓库根目录执行以下检查，按版本选择 `rc=2` 或 `rc=1`。确认 `BUILD.txt` 中的版本和提交均一致后再继续。

~~~sh
(
  set -e
  rc=2
  case "$rc" in
    1) manifest=fb59036e369e7b5ba76d49b3944a5c9579d8094616a05c679c5efb0159f48234 ;;
    2) manifest=38f9934df8b40c494605516bf4a1ccea76592f44ec04cf543f2ef896f8757033 ;;
    *) exit 1 ;;
  esac
  cd "dist/gitee-rc$rc"
  echo "$manifest  SHA256SUMS" | sha256sum -c -
  sha256sum -c SHA256SUMS
  unzip -tq "wslctl-0.1.0-rc.$rc-windows-x64.zip"
  unzip -p "wslctl-0.1.0-rc.$rc-windows-x64.zip" BUILD.txt
)
~~~

3. 获得补发授权后，先核对 Gitee 的[标签](https://gitee.com/linjialiang/wslctl/tags)和[发行版](https://gitee.com/linjialiang/wslctl/releases)。仅在标签缺失时按原提交创建并回读标签。若已有标签指向其他提交、发行说明不匹配或同名附件的内容不同，立即停止，保留原有内容。
4. 如缺少发行版，使用已核对的标签[创建预发布版本](https://help.gitee.com/repository/release/create)，保留原发行说明的 `Source` 行和完整校验清单。只补传缺失附件，最后传 `SHA256SUMS`。将四个附件重新下载到空目录并重复校验，确认标签仍指向原提交。
