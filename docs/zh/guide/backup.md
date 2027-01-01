# 备份、恢复与卸载

在「设置 → 目录」中修改备份目录。修改设置不会移动旧备份。要恢复其他目录中的记录，先将备份目录切换到对应位置。

## 导出一个实例

1. 打开「备份与恢复 → 备份」，点击「刷新」读取 WSL 实例列表。也可从「我的实例 → 管理」进入备份。
2. 在「选择已有实例」中选择一个实例。核对名称、位置、类型、运行和默认状态。备份名称自动生成，无需填写。
3. 保存工作，暂停业务写入，按应用要求单独备份数据库，关闭终端和 IDE。实例运行时先确认终止。导出后保持停止。挂载的 Windows 磁盘、其他卷及宿主机配置请另行备份。

新备份的 `metadata.json` 记录实例名、注册标识、WSL 版本、原目录、归属、停止前状态、默认标记、备份时间、文件大小和摘要。能识别时也记录登录自启、发行版、版本和架构。原机器上的状态仅供核对。

在实例目录之外选择本地固定磁盘上的受限目录，建议使用另一块加密磁盘。为所有导出预留空间。TAR 未加密，可能含敏感数据，禁止上传到代码仓库或问题报告。

使用 [Git 或 Gitea](software.md) 时，归档可能包含 Git 明文凭据、私有仓库、Gitea 数据库和服务密钥。Windows 账号的一次性初始密码读取功能不会随实例导出。依靠恢复副本前，请先完成管理员首次登录。

~~~powershell
.\wslctl-cli.exe backup --distro Debian-work --output E:\WSL-Backups --dry-run
~~~

核对清单后再将 `--dry-run` 改成 `--yes`。逐项检查结果。完整保留每个成功的 `backup-…` 目录中的 `filesystem.tar`、`metadata.json` 和 `SHA256SUMS`。另行保存可信摘要副本。忽略 `.partial-` 开头的中断目录。

## 核验与恢复

切换到「恢复」，点击「刷新」重新扫描设置中的备份目录。在「选择备份实例」中选一份备份，核对元数据。默认沿用原实例名，若已占用必须先改名。目标目录按安装根目录和实例名生成，也可浏览选择其他父目录。改名后请再次核对最终路径。

以扫描所得的实际路径替换示例备份目录。扫描核对元数据和大小，完整核验检查归档摘要及 TAR 结构。只恢复来源可信的备份，包括格式兼容的 DevKit 备份。

~~~powershell
.\wslctl-cli.exe backups --root E:\WSL-Backups
.\wslctl-cli.exe verify-backup --source E:\WSL-Backups\backup-123-Example
.\wslctl-cli.exe restore --source E:\WSL-Backups\backup-123-Example --distro Debian-copy --install-location D:\WSL\Debian-copy --dry-run
~~~

使用未占用的实例名和新的目录。确认后将 `--dry-run` 改为 `--yes`。副本独立注册，沿用原 WSL 版本。首次启动前隔离网络，再检查默认用户、密钥、服务、端口和应用数据。恢复失败可能留下部分登记，重试前先核实。

## 卸载实例

**注销会永久删除所选发行版及其中的数据。** 先核验独立备份。在「卸载管理」中刷新数量并选择一个已有实例。一次只可移除一个。核对详情、备份选项和提示，输入要求的确认文字。默认先备份到「设置」中的目录。没有实例时，选择框不可用，仍可刷新。可用下方命令预览。

~~~powershell
.\wslctl-cli.exe uninstall --distro Debian-work --backup-dir E:\WSL-Backups --new-default Ubuntu-lab --dry-run
~~~

移除默认实例且仍有普通实例时，需指定 `--new-default`。逐个目标用 `--confirm-name` 确认名称，外部实例还需 `--allow-external`。必须指定备份目录或明确选择 `--no-backup`。身份不明时先排查。

## 清理失效注册

手动删除安装目录后，WSL 可能仍保留实例注册。**注销会永久删除关联数据，目录丢失时无法备份。** 如果目录可能被移动、盘符有变化或还需恢复数据，请先停止操作。确认原磁盘在线可读，核对账号、实例名和原路径。

在**卸载管理**中找到目标，选择**清理失效注册…**，输入完整实例名并确认无需备份。只有实例已停止、安装目录确实缺失且归属核验通过时才可清理。磁盘离线、权限不足、注册冲突、应用内部实例及关联原盘均受保护。若只是目录内的虚拟磁盘文件丢失，请先排查，勿手动删除目录或注册表项。

使用命令行时，先查看列表并预览单个目标。

~~~powershell
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe cleanup-stale --distro Debian-work --dry-run --json
~~~

核对预览中的 `management.target`。仅在已确认放弃数据后，将下方示例中的 GUID 替换为 `management.target.id` 的完整值，保留花括号和引号。外部实例另需 `--allow-external`。若 `requiresNewDefault` 为 `true`，用 `--new-default` 指定要保留的普通实例。多个实例均失效时先清理非默认项。

~~~powershell
.\wslctl-cli.exe cleanup-stale --distro Debian-work --registration-id '{GUID}' --confirm-name Debian-work --no-backup
~~~

确认注销后，wslctl 会清理自身创建的登录启动项，并归档匹配的受管或恢复回执。失败或中断时刷新列表、核对默认项和结果，再决定如何处理。不要直接重试。需要彻底卸载时，清理完成后重新发起并确认。

## 彻底卸载 WSL

「彻底卸载 WSL」仅在刷新确认当前账号的所有实例均已移除后才可用。请先通过所属应用处理 Docker Desktop 等内部实例。存在关联原盘或身份异常时，先核实归属和数据，保留原盘。

关闭相关应用，确认其他用户已保存工作。管理员确认后会移除运行时，并为**所有用户**禁用 Linux 子系统及虚拟机平台，可能需要重启。命令行还需要 `--confirm-platform`。中断时请刷新列表并核对报告。
