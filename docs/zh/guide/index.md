# 快速开始

先用普通 Windows 账号[下载、核验并启动程序](installation.md)。向导首次显示英文。语言菜单选择**简体中文**后，当前页面立即切换并保存选择。命令行每次默认英文，加 `--lang zh-CN` 可单独切换本次输出。

## 操作前检查

在两个程序所在目录中执行以下命令。

~~~powershell
.\wslctl-cli.exe doctor --json
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components none --dry-run --json
~~~

诊断成功表示已取得报告。请核对 `prerequisitesMet`、`registered`、`targetEmpty` 和运行时字段。功能状态未知时可能需要原账号提权检查。安装预览校验参数并生成方案，实际磁盘空间、名称可用性和网络连通性还需单独检查。

## 按需选择入口

- 只需 [WSL 平台](platform.md)时，准备成功后关闭向导即可。
- 新建环境请[选择 Debian 或其他发行版](distributions.md)。受管 Debian 可在安装后补装开发工具。
- 重装 Windows 后，可[关联已有 VHDX](instances.md)或[从备份恢复](backup.md)。先保留原始数据。
- 已有中断任务请使用原账号[继续安装](recovery.md)。

切换管理员模式会打开新进程。切换前保存工作，核对 UAC 中的程序路径并使用同一账号授权，在新窗口重新选择目标实例。单独切换语言会保留当前表单与任务。
