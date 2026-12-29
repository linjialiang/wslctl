# 实例管理

在「我的实例」核对完整名称、目录、归属和运行状态。Windows 注销实例后可以复用名称，wsl 管家执行变更前还会核对注册 ID、版本、账号和位置。

| 状态 | 可用操作 |
| --- | --- |
| 受管 | 查看安装登记、核验来宾和补装软件 |
| 外部 | 作为独立发行版管理，卸载需额外确认 |
| 已恢复 | 新登记与来源分开保存 |
| 已关联 | 可备份原盘。单独卸载会被拒绝，批量卸载会跳过，有关联时禁止彻底卸载 |
| 受保护或未知 | 先核查归属，再考虑变更 |

WSL DevKit 3.0.0-alpha.26 使用独立状态目录。其待办和密钥继续由原程序管理，普通旧实例视为外部实例。请保留 DevKit 的原盘保护记录，以便 wsl 管家识别已关联磁盘。归属或保护状态无法确认时，请先核对原盘。

## 停止实例或设置登录自启

~~~powershell
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe stop --distro Debian-work --dry-run
.\wslctl-cli.exe autostart --distro Debian-work --enable --dry-run
.\wslctl-cli.exe autostart --distro Debian-work --disable --dry-run
~~~

将 `--dry-run` 改为 `--yes` 前请保存工作。停止会中断所选实例中的进程。先完成首次初始化，登录自启会在登录后核验身份，并使用 `/bin/sleep infinity` 保持兼容实例的会话。关闭自启仅影响以后的登录。Windows 策略可能延迟启动，系统服务需另行配置。

## 重装 Windows 后关联原盘

1. 另行备份磁盘，保管好解密凭据并确认盘符和读写权限。确保其他账号或虚拟机没有挂载该盘。
2. 扫描上级目录，工具会查找当前目录及一级子目录中的 `ext4.vhdx`。选择一块可信、离线的 WSL 2 ext4 磁盘和未使用的名称。
3. 预览并核对磁盘完整路径及注册名。原地注册使用原文件，请避免外部 `wsl --unregister` 操作，注销可能删除原盘。

~~~powershell
.\wslctl-cli.exe scan-disks --root D:\WSL --json
.\wslctl-cli.exe link --distro Debian-linked --path D:\WSL\Debian-work\ext4.vhdx --dry-run
~~~

确认后用 `wsl -l -v` 核对登记。继续工作前检查默认用户、服务、密钥和挂载。结果不明时先保留磁盘、核实注册情况。导出的 TAR 请使用[备份恢复](backup.md)。
