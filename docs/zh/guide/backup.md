# 备份、恢复与卸载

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

彻底卸载包括当前账号下 Docker Desktop 等应用的内部发行版，会移除运行时并为**所有用户**禁用相关 Windows 功能。此操作需管理员权限、逐项确认名称和 `--confirm-platform`。有关联原盘时禁止彻底卸载。操作中断时部分步骤可能已经完成，请刷新实例列表并核对报告。
