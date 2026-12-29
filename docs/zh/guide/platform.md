# WSL 平台与重启

向导检查当前登录账号能否调用 WSL 运行时。兼容基线为 **2.5.9**。版本符合要求且可正常使用时直接复用，缺少运行时则安装，版本偏低则更新，状态无法确认时先排查。

## 准备平台

进入安装向导，按提示使用原账号申请管理员授权并选择来源。单独准备 WSL 平台不会创建发行版。Windows 功能变更影响整台机器，请先保存各账号工作。

~~~powershell
.\wslctl-cli.exe prepare-wsl --dry-run --json
.\wslctl-cli.exe prepare-wsl --yes
.\wslctl-cli.exe online --json
~~~

核对预览后在管理员终端运行写入命令。等待平台准备及必要重启完成，再运行 `online`。

## 重启后继续

保留程序原位置。向导已启用自动继续时，用同一账号登录并核对 UAC。更新程序会在独立控制台执行 `wsl.exe --update`，核对 `wsl.exe --version` 后再查询 `wsl.exe --list --online`。请等待控制台自动关闭。若更新程序要求再次重启，下次运行时会复核结果。

CLI 不登记自动续装登录项。单独准备平台返回 `management.restartRequired` 为真时，重启后再运行 `prepare-wsl --yes`。有安装待办时改用 `resume --yes`。遇到 Windows 提示按键安装 WSL 时，退出该提示并回到向导。

## 更新失败

核对系统更新策略、Microsoft Store 访问和网络。先重试默认通道。要明确使用 Web 下载，可运行 `prepare-wsl --update --web-download --yes`。安装待办使用 `resume --web-download --yes`。

也可用 `--wsl-msi github` 或本地完整路径选择微软官方 x64 MSI。程序检查大小、摘要、发布者和 Windows 信任链，校验过程可能仍需联网。`--wsl-msi` 和 `--web-download` 只能选择其一。校验失败时停止查询发行版。

参阅[运行时诊断](../reference/diagnostics.md)与[微软 WSL 命令文档](https://learn.microsoft.com/zh-cn/windows/wsl/basic-commands)。
