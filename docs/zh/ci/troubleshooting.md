# 流水线故障排查

| 现象 | 检查与恢复 |
| --- | --- |
| 没有触发发布 | 核对对应的**公网仓库**是否收到 `main` 推送。启用发布流水线，清除旧的标签筛选条件。PR 和 GitHub 手动校验不会发布。 |
| GitHub 只有构建产物 | 在 **Windows release** 中分别检查 **Check main branch protection** 和 **build**。保护检查失败时，启用保护规则并在下一次合并 PR 时验证。若 **publish** 失败，核对 `contents: write` 和创建标签权限。 |
| 提示跳过版本 | 该版本已具备四个文件。需要新发行版时更新 Cargo 版本和锁文件。 |
| 远端 main 已前移 | 比较触发提交与公网分支最新提交。检查最近的构建记录，确认三站收到同一提交。 |
| 排队或中途终止 | 检查构建时长余额、节点架构、并发、可用内存、临时磁盘及超时设置。改用容量更大的隔离节点或降低 `CARGO_BUILD_JOBS`。 |
| APT、Rust、npm 或 fnm 下载失败 | 检查 HTTPS 出口、代理、CA 信任和[镜像](build-environment.md)。核对 fnm 清单摘要，再把可信原始 ZIP 预置到干净节点的缓存中。 |
| 缺少目标或资源编译器 | 核对 `rustup target list --installed`、`llvm-rc`、`llvm-ar`、`clang` 及 `x86_64-w64-mingw32-windres`。在临时节点重新准备环境。 |
| 未内嵌程序或 PE 格式错误 | 在同一检出目录执行 `bash scripts/ci/build/windows.sh`，重新编译 musl 静态程序和两个 x64 程序。保持 `CARGO_TARGET_DIR` 一致。 |
| HTTP 401 或 403 | 遇到 401，检查任务是否获得有效令牌。遇到 403，核对目标仓库、发行版权限和受保护标签规则。 |
| HTTP 404 | 首次发布前，查询标签或发行版可能返回 404。其他请求请核对仓库路径、访问权限和附件标识。 |
| CNB HTTP 406 | 查看失败操作并核对 [CNB API 请求头](cnb.md)。若新版本日志在 `Checking` 之后、`Creating` 之前停止，检查标签、发行版和 `main` 查询。不能凭 406 判定标签不存在。 |
| HTTP 429、短暂 5xx 或超时 | 读取请求只会有限重试。请遵守限流等待时间，检查服务是否可用。若写入中断，先核实远端状态，再按[恢复步骤](#中断后恢复)处理。 |
| 标签或摘要冲突 | 核对站点标签、源码提交、Cargo 版本、发布说明和摘要。内容不一致时停止，通过审核后的新版本发布变更。 |

## Gitee Go 发布日志

登录仓库，在 **wslctl Windows release** 中按推送的提交 SHA 查找运行记录。没有记录时核对[发布触发规则](gitee.md#首次启用)。已有记录时，找到最后一个带 `[gitee/release]` 前缀的阶段，查看该阶段的首条错误。

| 阶段或操作 | 排查方法 |
| --- | --- |
| `Check release credentials` | 检查 `ref_variable` 是否仅引用加密通用变量 `WSLCTL_GITEE_TOKEN`，发布任务是否有权读取。删除流水线内的同名变量。令牌只填原值，去掉空白、前缀和变量引用。核对[发布配置](gitee.md#首次启用)中的 `variables.WSLCTL_GITEE_REPO.default`。 |
| `Check push, repository and checkout` | 核对 `main` 推送、完整提交 SHA、工作区清洁状态及 `所有者/仓库路径`。排除 PR 和标签事件。 |
| `Validate and cross-compile` 或 `Package and verify Windows files` | 处理首个失败的测试、构建或打包检查。此时尚未开始创建标签。 |
| `Create tag` 或 `Create release` | 遇到 HTTP 400 或 415，检查 JSON 字段和请求类型。遇到 409 或 422，重试前先核对已有标签的 SHA 和发行版信息。禁止移动标签。 |
| `Upload` 或 `Download` | 检查附件权限、配额及发行版 ID，保留原始文件以便恢复。 |

分享日志前先脱敏，保留阶段、失败操作和 HTTP 状态码。请勿附带环境变量列表、远程仓库地址、认证请求头、原始 API 响应或带签名的下载链接。

## 中断后恢复

若 Gitee 缺少历史候选版本，请先按[补发步骤](gitee.md#补发历史预发布版本)恢复，再重新触发发布。

若只有一站失败，保留其他站的成功结果，在失败站点按原提交恢复。上传程序会先检查已有文件，再补传缺失项。使用同一批本地文件最多尝试三次，并核对每个回下载的附件。在 GitHub 使用 **Re-run failed jobs** 复用已有构建。Gitee 和 CNB 排查期间应尽量保留隔离任务工作区内的原始 `dist/`。重新运行可能产生不同的程序摘要。发现同名附件内容不符时保留旧版，另发修订版本。禁止将原标签改指其他提交。

报告故障时请提供平台、运行编号、标签、阶段、失败操作、退出码和脱敏错误。如有 HTTP 状态码，请一并提供。去除凭据、私有路径和临时下载链接。[版本发布流程](release.md)
