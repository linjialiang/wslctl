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

## 连接方式

| 连接方式 | 说明 |
| --- | --- |
| 跟随系统 | 使用当前 Windows 用户的代理设置。自动配置按目标网址解析。没有系统代理时检查代理环境变量 |
| 直接连接 | 隐藏代理输入框，工具发起的下载忽略代理环境变量 |
| 自定义代理 | 选择 HTTP、HTTPS、SOCKS V4 或 SOCKS V5，分别输入主机名或 IP 地址及端口（1–65535）。不支持账号密码 |

将 **WSL 代理** 设为 **跟随宿主机**，实例内的任务会沿用上方的连接方式。此时主机和端口输入框隐藏，测速和保存会忽略其中的内容。保存前切回具体协议，可以继续编辑原来的草稿。选择 **直接连接** 时，整行 WSL 代理都会隐藏。

需要单独设置 WSL 代理时，请选择协议并填写主机和端口。若 Windows 使用按网址分流的 PAC 脚本，实例内的工具无法用单个地址表达这些规则，请填写可达的 WSL 代理。保存时会校验输入并回读已保存的配置，实际连通性可用下方的测速检查。

继承 Windows 回环代理时，wsl 管家根据[实际网络模式](instances.md)选择地址。Mirrored 可使用 `127.0.0.1`。NAT 会尝试使用核验后的宿主机网关。无法识别网络模式时保留原代理地址。若代理只监听回环地址或证书与地址不符，请单独填写可供实例访问的代理。选择代理后，连接失败不会自动改为直连，也不会打开防火墙。

**代理仅作用于 wsl 管家发起的任务。** 自己通过终端或 SSH 登录时，请单独设置代理。Windows 或 WSL 自身的自动代理仍可生效。安装时选定的 APT 软件源和 Docker 镜像源会保留在实例中。

[APT 支持的代理协议](https://manpages.debian.org/trixie/apt/apt-transport-http.1.en.html)包括 HTTP、HTTPS 和 SOCKS V5。APT 和 Docker 拉取镜像均不支持 SOCKS V4，请按需为实例另设代理。

## 检查下载源

1. 在「下载源配置」或「镜像检测与推荐」选择**测试对象**。默认使用本机，也可以选择正在运行的普通实例。已停止的实例排在列表末尾，显示为灰色。受保护或无法核验的实例不可选。
2. 直接修改设置草稿后点击**测速**。请求从所选对象发出。实例测速使用其中的 `curl`，不会启动实例、安装工具或改用本机代测。测速不改变已保存的配置。
3. 不同来源可以并行测速，切换页面会取消未完成的检测。绿色数字表示有效样本的传输速度，红色表示失败。选用内置离线版时该行不显示测速按钮。Docker Hub 测速会核对清单并采样镜像层，按需获取授权。安装时仍会完整校验资源。
4. 「镜像检测与推荐」分别比较 Node.js 和 pnpm 的六个在线来源。采用推荐后核对草稿，再点击**保存设置**。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

最后一条要求 Debian-work 正在运行。网络设置摘要隐藏代理地址。检查结果中的 `unverified` 表示尚未验证。

## 联网范围

代理应用到 wsl 管家的资源下载、安装、依赖补装、重试、更新（含 Oh My Zsh）及 APT 修复。Windows 系统信任服务和你在终端中单独运行的程序有各自的网络配置。本机服务的健康检查直接访问本机。

在线更新平台时，指定代理或选择直连后使用官方 x64 MSI。安装发行版时，通过微软清单下载带 SHA-256 摘要的 x64 文件并在本机注册。依赖 Microsoft Store 且缺少可验证文件的发行版不会出现在该列表中。详见 [WSL 平台](platform.md)。

## 选择来源

| 资源 | 设置 |
| --- | --- |
| 工具代理 | `network set --mode system`、`direct` 或 `manual`。手动模式需 `--address`，可另设 `--wsl-address`。核对后加 `--yes` 保存 |
| Debian | `--apt-source` 可选 `ustc`、`official`、`tuna`、`aliyun`、`tencent` 或 `huawei`。新建初始默认中科大，补装默认保留现有源 |
| fnm | `--fnm-source github` |
| Node.js | `--node-source` 可选 `official`、`npmmirror`、`tencent`、`aliyun`、`tuna` 或 `huawei` |
| pnpm | `--pnpm-source` 可选 `official`、`npmmirror`、`tencent`、`tencent-cloud`、`huawei` 或 `huawei-mirror` |
| Docker Hub | `--docker-source` 可选 `official`（默认，官方）或 `domestic`（国内镜像） |

APT 先用隔离索引核对签名、发行代号和候选包，将需要变更的文件备份到 `/var/lib/wslctl/apt-backups/`，再启用 `/etc/apt/sources.list.d/wslctl.sources`。发现第三方改动时会停止替换。备份可能包含私有软件源信息。切源回退仅恢复配置文件。

如 APT 中另有按主机设置的第三方代理例外，程序会停止下载。请先核对实例中 `/etc/apt/apt.conf` 及 `/etc/apt/apt.conf.d/` 的代理规则。

需要内置 fnm、Oh My Zsh、Node.js 或 pnpm 时，请在 `wslctl-offline.exe` 的设置中分别选择。在线版和 CLI 不含这些归档。APT 离线补装还需要完整且已核验的依赖缓存。失败后请参阅[修复与续装](recovery.md)。

新装 Debian 开发环境时，只有选用国内镜像才会给日常用户配置对应的 Node.js 或 pnpm 镜像。内置和官方选项沿用工具的官方默认源。日后可在[账号管理](ssh.md)单独切换 root 或其他用户的镜像。fnm 自身的在线更新始终从 GitHub 获取。

## Docker Hub 镜像源

[Docker 守护进程的镜像配置](https://docs.docker.com/docker-hub/image-library/mirror/)对**所选 Debian 实例中所有从 Docker Hub 拉取镜像的操作**生效，包含 Gitea。其他镜像仓库、Docker Desktop 和其他实例保持不变。默认来源为 Docker Hub。请仅选择你信任的第三方镜像服务。

在 **设置 → 下载源配置 → Docker Hub** 选择新装 Docker 的默认来源。**官方**（`official`）使用 Docker Hub，切回时只移除 wsl 管家管理的镜像。**国内镜像**（`domestic`）按以下顺序一次写入三个地址。

~~~json
{
  "registry-mirrors": [
    "https://docker.m.daocloud.io",
    "https://docker.1ms.run",
    "https://docker.xuanyuan.me"
  ]
}
~~~

点击**测速**后，所选测试对象会并行测试三个站点，整组限时 30 秒。`2/3 · 8.2 MiB/s` 表示两个站点返回了有效样本，最快速度为 8.2 MiB/s。超时会保留已取得的有效结果，全部失败时显示「连接失败」。测速和自动推荐都不会改变镜像顺序或移除站点。

旧版的全局单镜像偏好会映射为「国内镜像」。已安装实例和未完成任务保留原来源。要单独切换已有实例，请在**软件管理**选择 Docker 后修改来源，或使用 `configure`。旧脚本在指定实例时仍可传入旧单站标识。`network set` 会把旧标识映射为 `domestic`，并同时设置代理模式。下例使用系统代理。

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source domestic --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source domestic
~~~

wsl 管家仅管理 `/etc/docker/daemon.json` 中的 `registry-mirrors`，保留其他选项。修改前在 `/var/lib/wslctl/docker-backups` 备份，修改后重新加载配置并核对生效的地址及顺序。核验失败时尝试回滚。若检测到手动配置冲突，会保留原配置。请核对配置文件和 `docker info` 中的镜像列表，保留备份。

Gitea 首次拉取镜像前还会核对 Docker 守护进程的 HTTPS 代理。请确保它与 WSL 的有效代理一致，绕过列表仅包含本机地址。无法保证所选连接方式时，程序会停止拉取。可按 [Docker 守护进程代理说明](https://docs.docker.com/engine/daemon/proxy/) 核对配置，或预先导入与项目清单摘要一致的镜像。wsl 管家不会自动改写守护进程的代理。
