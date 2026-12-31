# 实例管理

## 检查 WSL 2 网络模式

从标题栏的网络按钮查看配置模式和实际运行模式。启动向导不会主动唤醒已停止的实例。选择「启动并验证」会启动提示中的实例。手动验证通过后，已停止实例在本次 Windows 启动期间可沿用结果。运行中的实例在变更前会重新检测。全新系统可先准备 WSL 平台。

非 NAT 模式下可查看实例、导出诊断、修改应用偏好及备份数据。先保存工作，再选择「切换到 NAT」。程序会在原文件旁备份已有的 `%USERPROFILE%\.wslconfig`，并写入 `networkingMode=nat`。变更影响当前账号的所有 WSL 2 实例。请手动重启 WSL 或 Windows 后重新检测。若仍受限，请检查系统策略、WSL 版本和实际网络模式是否回退到了 VirtioProxy。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set-nat --dry-run
.\wslctl-cli.exe network set-nat --yes
# 手动重启 WSL 或 Windows 后
.\wslctl-cli.exe network verify-nat --distro Debian-work
~~~

## 查看实例

可直接在列表中启动或停止实例。「管理」中可进入[账号管理](ssh.md)、设置登录自启、软件管理及备份。

在「我的实例」查看运行状态、是否默认及登录自启，点击**管理**核对完整名称、目录和归属。Windows 注销实例后可以复用名称，wsl 管家执行变更前还会核对注册 ID、版本、账号和位置。

| 状态 | 可用操作 |
| --- | --- |
| 受管 | 查看安装登记、核验来宾和补装软件 |
| 外部 | 作为独立发行版管理，卸载需额外确认 |
| 已恢复 | 新登记与来源分开保存 |
| 已关联 | 可备份原盘。单独卸载会被拒绝，批量卸载会跳过，有关联时禁止彻底卸载 |
| 受保护或未知 | 先核查归属，再考虑变更 |

WSL DevKit 使用独立状态目录。其待办和密钥继续由原程序管理，普通旧实例视为外部实例。请保留 DevKit 的原盘保护记录，以便 wsl 管家识别已关联磁盘。归属或保护状态无法确认时，请先核对原盘。

## 设置默认实例

直接运行 `wsl` 时，WSL 会打开当前 Windows 账号的默认实例。在「我的实例」中，绿色「默认」标记表示当前默认项。找到目标实例，打开「管理」并点击「设为默认」，等待列表刷新。

受管、外部、已恢复和已关联的实例通过身份核验后都可设为默认，运行中和已停止的实例均可选择。切换不会启动或停止实例，也不会更改登录自启设置。应用内部实例和身份异常的实例无法设为默认。

在命令行中，先从实例列表复制完整名称。以 `Debian-work` 为例，先预览，确认目标后执行，再检查 `wsl -l -v` 中的星号是否移到目标实例。

~~~powershell
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe set-default --distro Debian-work --dry-run
.\wslctl-cli.exe set-default --distro Debian-work --yes
wsl -l -v
~~~

重复选择当前默认实例不会写入变更。若切换失败或无法核实结果，请刷新列表并运行 `wsl -l -v` 核对实际默认项。

## 停止实例或设置登录自启

~~~powershell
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
