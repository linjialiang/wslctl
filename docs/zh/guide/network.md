# 网络与镜像

## 在向导中配置下载

1. 在左侧栏「开发与网络」下选择**代理设置**，在右侧选择连接方式和下载源。
2. 需要比较镜像时，可在 Windows 上预检，或填写受管 Debian 实例名，启动实例并在 Linux 中实测。采用推荐或恢复默认只会更新当前表单。
3. 保存后设置生效并返回原页面。取消或从侧栏切换到其他页面会放弃未保存的修改。

软件下载失败时，也可从错误提示中进入代理设置。保存或取消后会返回原提示，由你选择重试或暂停安装。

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
| Docker Hub | `--docker-source official`（默认）、`daocloud` 或 `1ms` |

APT 先用隔离索引核对签名、发行代号和候选包，将需要变更的文件备份到 `/var/lib/wslctl/apt-backups/`，再启用 `/etc/apt/sources.list.d/wslctl.sources`。发现第三方改动时会停止替换。备份可能包含私有软件源信息。切源回退仅恢复配置文件。

fnm 和 Oh My Zsh 提供内置备用资源。fnm 下载停滞后，可按提示切至内置版本。离线补装 Node.js、pnpm 和 APT 软件需要完整且已核验的归档。仅有版本基线时仍需下载。失败后请参阅[故障恢复](recovery.md)。

## Docker Hub 镜像源

[Docker 守护进程的镜像配置](https://docs.docker.com/docker-hub/image-library/mirror/)对**所选 Debian 实例中所有从 Docker Hub 拉取镜像的操作**生效，包含 Gitea。其他镜像仓库、Docker Desktop 和其他实例保持不变。默认直连 Docker Hub。请仅选择你信任的第三方镜像服务。

| 选项 | 地址 |
| --- | --- |
| `official` | Docker Hub 官方源，不添加加速地址 |
| `daocloud` | `https://docker.m.daocloud.io` |
| `1ms` | `https://docker.1ms.run` |

在**代理设置**中或通过 `network set` 选择新装 Docker 时的默认来源。命令会同时设置代理模式，请先核对现有代理。下例使用系统代理。针对单个实例，选择 Docker 并给 `install` 或 `configure` 加上 `--docker-source`。要恢复官方源，请选择 `official`。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source daocloud --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source 1ms
~~~

wsl 管家仅管理 `/etc/docker/daemon.json` 中的 `registry-mirrors`，保留其他选项。修改前在 `/var/lib/wslctl/docker-backups` 备份，修改后重新加载配置并核对生效的镜像地址。若原有镜像配置冲突，请检查守护进程配置及服务当前状态，避免删除配置或备份来绕过检查。
