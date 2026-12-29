# 命令行参考

在 Windows 终端运行 `wslctl-cli.exe [--lang en|zh-CN] <命令> [选项]`。各级命令可加 `--help` 查看帮助。语言仅作用于本次调用。`--lang` 可放在命令前后，也可使用 `--lang=zh-CN`。省略时默认英文，独立于向导设置。

~~~powershell
.\wslctl-cli.exe --help
.\wslctl-cli.exe --lang zh-CN recovery --help
.\wslctl-cli.exe doctor --lang en --json
.\wslctl-cli.exe install --distribution Debian --distro Demo --user dev --components none --dry-run --json
~~~

## 命令列表

| 命令 | 用途与主要参数 |
| --- | --- |
| `doctor` | 检查 Windows，可选 `--distro` 和 `--install-location`。单独使用 `--network` 主动检测联网 |
| `list` | 列出组件和 ID。已注册实例请用 `instances` |
| `prepare-wsl`、`online` | [准备或更新 WSL](../guide/platform.md)，然后查询在线列表 |
| `install` | 可选择 `--windows-only`，或用 `--user` 配合 `--profile base`、`--components` 二选一配置受管环境。多个组件 ID 用英文逗号分隔，避免插入空格 |
| `install-native` | 使用 `--distribution`、`--distro` 和 `--root` 原生安装 |
| `scan-disks`、`link` | 扫描 `--root`，核对 `--distro` 和 `--path` 后[关联磁盘](../guide/instances.md) |
| `configure`、`check` | 补装或核验受管实例。`check --windows-only` 只核对实例身份。来宾检查可能启动实例 |
| `upgrade-agent` | 仅在存在兼容的 wsl 管家记录时，明确指定 `--distro` 和 `--yes` 升级管理助手。原 DevKit 任务请使用原产品继续 |
| `update` | 用 `--component ohmyzsh --distro <名称> --yes` 更新 Oh My Zsh |
| `resume` | 使用原 Windows 账号继续任务，沿用已保存的选择 |
| `recovery status`、`recovery inspect-guest`、`recovery reset` | 依次用于检查本地待办、启动并检查目标、隔离待办记录。参见[故障恢复](../guide/recovery.md) |
| `instances`、`stop`、`autostart` | 列出实例、停止指定发行版或以 `--enable` / `--disable` 设置登录自启 |
| `backup`、`backups`、`verify-backup`、`restore`、`uninstall` | [导出、扫描、核验、恢复或卸载](../guide/backup.md) |
| `ssh-keys` | 为已核验实例和账号[检查或授权密钥](../guide/ssh.md) |
| `network show`、`network set`、`network test` | [检查或设置代理与镜像](../guide/network.md) |
| `diagnostics` | 生成[诊断报告](diagnostics.md)。`--snapshot` 只读取本地事件和待办信息 |

## 自动化

支持预览的子命令请先执行 `--dry-run`。非交互写入需明确指定 `--yes` 并满足操作所需的额外目标确认。两个开关互斥。Git 身份和 SSH 口令通过各自支持的标准输入选项传递，禁止将凭据放入命令参数。

若允许单独的 Git 软件包故障时暂缓安装，请选择 Git 并在 `install`、`configure` 或 `resume` 后明确加 `--allow-git-fallback`。签名异常或包管理器故障仍需停止。

使用 `--json` 时解析单个 JSON 结果、进程退出码及稳定标识。根据[退出码](diagnostics.md)处理重启、取消及部分完成情况。翻译后的文字仅供展示。需要完整提权结果时，请使用同一 Windows 账号的管理员终端。
