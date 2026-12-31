# 备份、恢复与卸载

备份单个实例可从「我的实例 → 管理 → 备份实例」进入。需要批量操作时，在「备份与恢复 → 批量备份」中勾选目标并确认停止提示。备份目录统一在「设置」中修改。更改后，原有备份仍在原目录。

## 导出所选实例

先保存工作，暂停业务写入，按应用要求单独备份数据库，关闭终端和 IDE。备份会依次停止所选实例，完成后保持停止。挂载的 Windows 磁盘、其他卷及宿主机配置请另行备份。

在实例目录之外选择本地固定磁盘上的受限目录，建议使用另一块加密磁盘。为所有导出预留空间。TAR 未加密，可能含敏感数据，禁止上传到代码仓库或问题报告。

使用 [Git 或 Gitea](software.md) 时，归档可能包含 Git 明文凭据、私有仓库、Gitea 数据库和服务密钥。Windows 账号的一次性初始密码读取功能不会随实例导出。依靠恢复副本前，请先完成管理员首次登录。

~~~powershell
.\wslctl-cli.exe backup --distro Debian-work --distro Ubuntu-lab --output E:\WSL-Backups --dry-run
~~~

核对清单后再将 `--dry-run` 改成 `--yes`。逐项检查结果。完整保留每个成功的 `backup-…` 目录中的 `filesystem.tar`、`metadata.json` 和 `SHA256SUMS`。另行保存可信摘要副本。忽略 `.partial-` 开头的中断目录。

## 核验与恢复

以扫描所得的实际路径替换示例备份目录。扫描核对元数据和大小，完整核验检查归档摘要及 TAR 结构。只恢复来源可信的备份，包括格式兼容的 DevKit 备份。

~~~powershell
.\wslctl-cli.exe backups --root E:\WSL-Backups
.\wslctl-cli.exe verify-backup --source E:\WSL-Backups\backup-123-Example
.\wslctl-cli.exe restore --source E:\WSL-Backups\backup-123-Example --distro Debian-copy --install-location D:\WSL\Debian-copy --dry-run
~~~

使用全新名称和目录。确认后将 `--dry-run` 改为 `--yes`。副本独立注册，沿用原 WSL 版本。首次启动前隔离网络，再检查默认用户、密钥、服务、端口和应用数据。恢复失败可能留下部分登记，重试前先核实。

## 卸载实例

**注销会永久删除所选发行版及其中的数据。** 先核验独立备份。在卸载向导中核对清单并输入要求的确认文字。可用下方命令预览。

~~~powershell
.\wslctl-cli.exe uninstall --distro Debian-work --backup-dir E:\WSL-Backups --new-default Ubuntu-lab --dry-run
~~~

移除默认实例且仍有普通实例时，需指定 `--new-default`。逐个目标用 `--confirm-name` 确认名称，外部实例还需 `--allow-external`。必须指定备份目录或明确选择 `--no-backup`。普通 `--all` 会跳过受保护的关联原盘。身份不明时先排查。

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

彻底卸载包括当前账号下 Docker Desktop 等应用的内部发行版，会移除运行时并为**所有用户**禁用相关 Windows 功能。此操作需管理员权限、逐项确认名称和 `--confirm-platform`。存在关联原盘或身份异常实例时禁止彻底卸载。操作中断时部分步骤可能已经完成，请刷新实例列表并核对报告。
