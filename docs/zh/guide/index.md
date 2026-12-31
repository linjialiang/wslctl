# 快速开始

## 按任务选择页面

- **安装前检查**核对虚拟化、磁盘和 WSL 安装条件。执行变更前请先查看标题栏中的 [WSL 2 网络模式](instances.md)。
- **导出诊断**生成本地快照或诊断包，便于排查错误。对外分享前请检查内容。
- **修复与续装**检查中断的安装任务，根据结果选择修复或继续安装。
- **设置**集中管理安装根目录和备份目录。点击「浏览」后可在地址栏粘贴路径，快速定位隐藏目录。默认值分别是 `%LOCALAPPDATA%\wslctl\instances` 和 `%LOCALAPPDATA%\wslctl\backups`。「恢复默认」只修改表单，点击「保存」后应用于后续任务。
- 选中文本后按 **Ctrl+C** 复制，编辑框中按 **Ctrl+V** 粘贴。普通弹窗点击遮罩或按 Esc 关闭。[安装完成账号信息](ssh.md)需要明确确认。

先用普通 Windows 账号[下载、核验并启动程序](installation.md)。向导首次显示英文。在右上角的语言下拉菜单中选择**简体中文**，向导会保留当前表单和任务，并记住语言选择。命令行每次默认英文，加 `--lang zh-CN` 可单独切换本次输出。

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

在左侧栏选择[**设置**](network.md)可配置下载源。选择侧栏底部的**关于与致谢**可查看版本、作者与致谢信息。两个页面均在右侧打开。

需要管理员权限时，请先保存工作，再选择左侧栏底部的**切换到管理员**。核对 UAC 中的程序路径，使用同一账号授权，在新窗口中重新选择目标实例。原按钮位置会显示绿色的**管理员模式**标识。
