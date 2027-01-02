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
| `gitea initial-password` | 指定 `--distro <名称>`，仅显示一次 `wslctl-admin` 的临时密码。需要交互终端，拒绝重定向和 `--json` |
| `upgrade-agent` | 仅在存在兼容的 wsl 管家记录时，明确指定 `--distro` 和 `--yes` 升级管理助手。原 DevKit 任务请使用原产品继续 |
| `update` | 用 `--component ohmyzsh --distro <名称> --yes` 更新 Oh My Zsh |
| `resume` | 使用原 Windows 账号继续任务，沿用已保存的选择 |
| `recovery status`、`recovery inspect-guest`、`recovery reset` | 依次用于检查本地待办、启动并检查目标、隔离待办记录。参见[修复与续装](../guide/recovery.md) |
| `instances`、`stop`、`autostart` | 列出实例、停止指定发行版或以 `--enable` / `--disable` 设置登录自启 |
| `set-default` | 用 `--distro <完整名称>` 为当前 Windows 账号[设置默认实例](../guide/instances.md#设置默认实例)。用 `--dry-run` 预览，非交互执行需加 `--yes` |
| `backup`、`backups`、`verify-backup`、`restore`、`uninstall` | [导出、扫描、核验、恢复或卸载](../guide/backup.md) |
| `cleanup-stale` | 用 `--distro <名称> --dry-run` 预览单个目录已丢失的实例。[清理失效注册](../guide/backup.md#清理失效注册)需 `--registration-id`、`--confirm-name` 和 `--no-backup` |
| `accounts` | [账号管理](../guide/ssh.md)。支持 `list`、`create`、`shell`、`default`、`password`、`disable-password`、`delete`、`ssh` |
| `ssh-keys` | [管理登录密钥](../guide/ssh.md)。用 `--uid` 或 `--root` 指定账号，可选 `--apply`、`--rotate`、`--bind`、`--clear` |
| `network set-mode`、`network verify-mode` | 用 `--mode` [选择 WSL 2 网络模式](../guide/instances.md)，用 `--dry-run` 预览或 `--yes` 应用。核验实际模式时指定 `--distro <名称>` |
| `network set-nat`、`network verify-nat` | 保留原有命令，分别用于切换到 NAT 和专门核验 NAT |
| `network show`、`network set`、`network test` | [检查或设置代理与镜像](../guide/network.md)。`set --mode system\|direct\|manual --yes` 保存连接方式。系统或手动模式可另加 `--wsl-address`，手动模式还需 `--address`。测试默认使用本机，`--distro` 只接受已运行且身份可核验的普通实例 |
| `diagnostics` | 生成[导出诊断](diagnostics.md)。`--snapshot` 只读取本地事件和待办信息 |

`set-default --distro Debian-work --yes --json` 在 `management` 中返回原默认实例名 `previousDefault` 和目标实例名 `newDefault`。`wouldChange` 表示两者是否不同，`changed` 表示本次是否已完成并核实切换。预览时 `changed` 始终为 `false`。

`instances --json` 的 `management.issues` 按注册 ID 给出异常原因 `reason`、识别到的归属 `origin` 和清理资格 `canCleanup`。仅对允许清理的目标运行 `cleanup-stale` 预览。根据 `management.requiresExternalConsent` 和 `management.requiresNewDefault` 补充 `--allow-external` 和 `--new-default`。非交互执行还需 `--yes`。清理不支持 `--all` 或 `--purge`。

## Git、Docker 和 Gitea 选项

以下参数适用于 `install` 和 `configure`。首次登录、HTTPS 证书核验与局域网设置见[软件指南](../guide/software.md)。

| 选项 | 适用范围与默认值 |
| --- | --- |
| `--git-credential-store on` 或 `off` | 适用于 Git。新装默认 `on`。日常账号使用的 `store` 助手会明文保存凭据 |
| `--docker-source official` 或 `--docker-source domestic` | Docker Hub 默认使用官方源。`domestic` 同时配置[三个国内镜像](../guide/network.md)，对整个实例生效，包含 Gitea。`network set` 设置新装默认值，`resume` 可指定续装来源 |
| `--gitea-access local` 或 `lan` | 需选择 `--components gitea`。默认使用本机 HTTP，局域网模式启用 HTTPS |
| `--gitea-host <主机>` | 仅局域网模式必填。填写私网 IPv4 地址或能解析到该地址的域名 |
| `--gitea-web-port <端口>`、`--gitea-ssh-port <端口>` | 默认分别为 3000 和 2222。安装前选择 1 至 65535 之间的两个不同端口 |

对受管实例执行 `check --profile base --user dev --distro Debian-work --json`，查看 `windows` 下的 `gitCredentialStore`、`dockerSource`、`gitea`、`giteaUrl`、`giteaFingerprint` 和 `giteaReachable`。最后一项表示 Windows 是否能连通两个 TCP 端口。若为 `false`，即使来宾核验通过，也需检查域名解析、转发和防火墙规则。

## 自动化

支持预览的子命令请先执行 `--dry-run`。非交互写入需明确指定 `--yes` 并满足操作所需的额外目标确认。两个开关互斥。Git 身份和 SSH 口令通过各自支持的标准输入选项传递，禁止将凭据放入命令参数。

APT 包进度和交互提示输出到标准错误流。交互终端可按 `r` 重试，出现暂缓选项时按 `s` 跳过并继续，也可按提示暂停。`--json` 保留机器可读输出。无人值守时遇到需要人工决定的选项会停止。退出码 `4` 表示部分完成，请先核对[软件包结果](diagnostics.md)再补装。

若允许单独的 Git 软件包故障时暂缓安装，请选择 Git 并在 `install`、`configure` 或 `resume` 后明确加 `--allow-git-fallback`。签名异常或包管理器故障仍需停止。

使用 `--json` 时解析单个 JSON 结果、进程退出码及稳定标识。根据[退出码](diagnostics.md)处理重启、取消及部分完成情况。翻译后的文字仅供展示。需要完整提权结果时，请使用同一 Windows 账号的管理员终端。
