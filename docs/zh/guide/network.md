# 网络与镜像

## 保存设置

打开左侧 **设置**，可以一起修改存储目录、连接方式和下载源。**恢复默认**和**采用推荐并返回**只会改动草稿。点击 **保存设置** 后应用到当前 Windows 账号。取消或切换到其他页面会放弃未保存的修改。

安装中遇到下载失败，也可以从错误提示进入设置。保存或取消后会返回原提示，由你决定重试或暂停。保存新路径不会迁移已有实例、归档或未完成的任务。

## 设置存储目录

点击目录右侧的 **浏览**，在 Windows 选择窗口中选中一个本地固定磁盘上的普通文件夹。可以在地址栏粘贴路径定位。取消选择会保留原值。两个目录须独立，不能相同或相互包含。请避开驱动器根目录、目录链接以及 wslctl 和旧版 WSL DevKit 的状态目录。

| 设置 | 默认位置 | 选择示例 |
| --- | --- | --- |
| 安装根目录 | `%LOCALAPPDATA%\wslctl\instances` | 已注册实例位于 `D:\WSL\Debian` 时，可选 `D:\WSL` 作为新实例的父目录。不能选已有实例本身或其子目录 |
| 备份目录 | `%LOCALAPPDATA%\wslctl\backups` | 可选 `E:\WSL-Backups`。不要选已注册实例、它的父目录或子目录 |

保存时会重新检查目录。若代理或下载源设置保存失败，程序会尝试还原原来的目录设置。要恢复默认目录及网络设置，请点击 **恢复默认**，核对后再保存。

## 测试代理

1. 选择连接方式，点击右侧 **测试**。绿色勾表示 Windows 能读取微软的发行版清单，红色叉表示连接或内容校验失败。
2. 输入已登记的 WSL 2 实例名，点击 **WSL 测试** 行右侧的 **测试**。这会启动指定实例，检查实际网络模式，并用实例中的 `curl` 验证连接。
3. 两端结果不一致时，检查代理软件的监听地址及防火墙。可以为 WSL 指定单独的代理，不必改变 Windows 系统设置。

| 连接方式 | 行为 |
| --- | --- |
| 跟随系统 | 显示当前 Windows 用户的静态代理地址。PAC 或自动发现配置按目标网址解析。没有 Windows 代理时，依次检查 `HTTPS_PROXY`、`ALL_PROXY` 和 `HTTP_PROXY`，界面以 ENV 标识环境变量 |
| 直接连接 | 隐藏两个代理地址，忽略之前的地址及代理环境变量 |
| 自定义 HTTP | 手动输入 `http://主机:端口`。仅支持无认证 HTTP 代理，请勿填写账号或密码 |

在 [WSL NAT 模式](instances.md) 下，Linux 的 `127.0.0.1` 指向实例自身。WSL 代理留空时，wsl 管家会把跟随的 Windows 回环地址转换成经核对的宿主机网关地址，端口不变。只监听 Windows 回环地址的服务可能无法从该网关访问。若系统使用按网址分流的 PAC 脚本，请明确填写 WSL 代理地址。程序不会为代理开放防火墙，也不会在代理失败后自动改成直连。

切换网络模式会保留代理设置。若在[镜像模式](https://learn.microsoft.com/zh-cn/windows/wsl/networking#mirrored-mode-networking)下无法核验网关，可在 **WSL 代理** 中手动填写 Windows 代理的 IPv4 回环地址和实际端口，例如 `http://127.0.0.1:1080`，再执行 WSL 测试。None 模式会断开 WSL 网络。

## 检查下载源

在每个来源右侧点击 **测速**，从 Windows 限量读取实际资源。绿色数字表示该次网络传输速率，红色叉表示未取得有效样本。内置 fnm 无需下载。Docker Hub 测速使用指定镜像的清单和镜像层，认证失败不会计为成功。测速结果不能替代安装时的完整性校验。

要对比 Node.js、pnpm 的多个镜像及 fnm 的可用性，点击 **比较镜像速度**。可从 Windows 预检，也可填写受管 Debian 实例名进行实测。应用推荐前请核对版本、归档及摘要的检查结果。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

最后一条会启动受管实例。网络设置摘要隐藏代理地址。检查结果中的 `unverified` 表示尚未验证。

## 联网范围

代理应用到 wsl 管家的资源下载、安装、依赖补装、重试、更新及 APT 修复。Windows 系统信任服务和你在终端中单独运行的程序有各自的网络配置。本机服务的健康检查直接访问本机。

指定代理或选择直连后，平台更新使用官方 x64 MSI。安装发行版时，通过微软清单下载带 SHA-256 摘要的 x64 文件并在本机注册。依赖 Microsoft Store 且缺少可验证文件的发行版不会出现在该列表中。详见 [WSL 平台](platform.md)。

## 选择来源

| 资源 | 设置 |
| --- | --- |
| 工具代理 | `network set --mode system`、`direct` 或 `manual`。手动模式需 `--address`，可另设 `--wsl-address`。核对后加 `--yes` 保存 |
| Debian | `--apt-source ustc` 或 `official`。新建采用设置中的默认值，初始为中科大。补装默认保留现有源 |
| fnm | `--fnm-source github` 或 `builtin` |
| Node.js 与 pnpm | `--node-source` 与 `--pnpm-source` 均可独立选择 `official`、`npmmirror` 或 `tencent` |
| Docker Hub | `--docker-source official`（默认）、`daocloud` 或 `1ms` |

APT 先用隔离索引核对签名、发行代号和候选包，将需要变更的文件备份到 `/var/lib/wslctl/apt-backups/`，再启用 `/etc/apt/sources.list.d/wslctl.sources`。发现第三方改动时会停止替换。备份可能包含私有软件源信息。切源回退仅恢复配置文件。

如 APT 中另有按主机设置的第三方代理例外，程序会停止下载。请先核对实例中 `/etc/apt/apt.conf` 及 `/etc/apt/apt.conf.d/` 的代理规则。

fnm 和 Oh My Zsh 提供内置备用资源。fnm 下载停滞后，可按提示切至内置版本。离线补装 Node.js、pnpm 和 APT 软件需要完整且已核验的归档。仅有版本基线时仍需下载。失败后请参阅[修复与续装](recovery.md)。

## Docker Hub 镜像源

[Docker 守护进程的镜像配置](https://docs.docker.com/docker-hub/image-library/mirror/)对**所选 Debian 实例中所有从 Docker Hub 拉取镜像的操作**生效，包含 Gitea。其他镜像仓库、Docker Desktop 和其他实例保持不变。默认来源为 Docker Hub。请仅选择你信任的第三方镜像服务。

| 选项 | 地址 |
| --- | --- |
| `official` | Docker Hub 官方源，不添加加速地址 |
| `daocloud` | `https://docker.m.daocloud.io` |
| `1ms` | `https://docker.1ms.run` |

在 **设置** 中或通过 `network set` 选择新装 Docker 时的默认来源。命令会同时设置代理模式，请先核对现有代理。下例使用系统代理。针对单个实例，选择 Docker 并给 `install` 或 `configure` 加上 `--docker-source`。要恢复官方源，请选择 `official`。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source daocloud --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source 1ms
~~~

wsl 管家仅管理 `/etc/docker/daemon.json` 中的 `registry-mirrors`，保留其他选项。修改前在 `/var/lib/wslctl/docker-backups` 备份，修改后重新加载配置并核对生效的镜像地址。若原有镜像配置冲突，请检查守护进程配置及服务当前状态，避免删除配置或备份来绕过检查。

Gitea 首次拉取镜像前还会核对 Docker 守护进程的 HTTPS 代理。请确保它与 WSL 的有效代理一致，绕过列表仅包含本机地址。无法保证所选连接方式时，程序会停止拉取。可按 [Docker 守护进程代理说明](https://docs.docker.com/engine/daemon/proxy/) 核对配置，或预先导入与项目清单摘要一致的镜像。wsl 管家不会自动改写守护进程的代理。
