# 网络与镜像

## 区分宿主与实例网络

网络设置按当前 Windows 账号保存，作用于 wsl 管家。系统模式依次读取 `HTTPS_PROXY`、`ALL_PROXY`、`HTTP_PROXY` 和 Windows 静态代理。直连模式跳过代理。手动模式可填写无认证的 `http://主机:端口`。请勿在网址中填写凭据。若实例无法访问 Windows 代理，可另设 WSL 地址。NAT 模式下，来宾中的回环地址通常指向 Linux 自身。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

最后一条会启动受管实例。Windows 预检成功后仍需核对 Linux 网络。请逐项查看状态，留意 `unverified`。先确认版本元数据、归档及摘要完整，再比较速度。推荐项需明确应用。原生 WSL 命令、Microsoft Store 和 APT 各自使用独立的网络设置。

## 选择来源

| 资源 | 设置 |
| --- | --- |
| 工具代理 | `network set --mode system`、`direct` 或 `manual`。手动模式需 `--address`，可另设 `--wsl-address`。核对后加 `--yes` 保存 |
| Debian | `--apt-source ustc` 或 `official`。新建默认中科大镜像，补装默认保留现有源 |
| fnm | `--fnm-source github` 或 `builtin` |
| Node.js 与 pnpm | `--node-source` 与 `--pnpm-source` 均可独立选择 `official`、`npmmirror` 或 `tencent` |

APT 先用隔离索引核对签名、发行代号和候选包，将需要变更的文件备份到 `/var/lib/wslctl/apt-backups/`，再启用 `/etc/apt/sources.list.d/wslctl.sources`。发现第三方改动时会停止替换。备份可能包含私有软件源信息。切源回退仅恢复配置文件。

fnm 和 Oh My Zsh 提供内置备用资源。fnm 下载停滞后，可按提示切至内置版本。离线补装 Node.js、pnpm 和 APT 软件需要完整且已核验的归档。仅有版本基线时仍需下载。失败后请参阅[故障恢复](recovery.md)。
