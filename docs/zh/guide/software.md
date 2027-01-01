# 软件与开发工具

受管 Debian 基础配置包括日常账号、`~/project`、sudo 组、systemd 和 WSL 默认用户。基础安装初始锁定密码，向导会在[账号设置](ssh.md)时为新日常用户生成密码。开户时可能重启所选实例。

## 选择组件

使用 `list --json` 查看组件 ID、分组和推荐项。「本页推荐」等操作仅影响当前页签。向导首次默认不选额外软件。CLI 的 `--profile base` 和未指定组件的 `configure` 采用基础计划。**基础计划不含 Gitea，需单独选择。**

~~~powershell
.\wslctl-cli.exe list --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components zsh,eza --dry-run
.\wslctl-cli.exe install --distro Debian-work --user dev --components pnpm --dry-run
~~~

| 选项 | 影响 |
| --- | --- |
| Oh My Zsh | 自动带入 Git 和 Zsh。自动建议与语法高亮只依赖 Zsh |
| Git | 提示输入提交姓名与邮箱。自动化用 `--git-identity-stdin` 读取含 `name` 和 `email` 的单行 JSON |
| SSH | 安装服务。可在[账号管理](ssh.md)中设置端口和管理密钥 |
| Docker Engine | 日常账号加入 docker 组后具有相当于 root 的权限。可为整个实例选择 [Docker Hub 来源](network.md) |
| Compose、Buildx 或 Gitea | 任选一项都会自动带入本地 Docker Engine。Gitea 运行在独立容器中 |
| pnpm | 依赖 Node.js LTS，后者依赖 fnm |
| 完整升级 Debian | 最后执行。APT 先模拟，禁止自动移除软件包。后续步骤失败时保留已生效的变更 |

## 使用内置离线版

在 `wslctl-offline.exe` 的「设置 → 下载源配置」中，可分别为 fnm、Oh My Zsh、Node.js 长期支持版和 pnpm 选择内置离线版。精简 GUI 和 CLI 不含这些归档。APT 依赖、发行版文件和容器镜像仍可能需要联网。具体来源和按用户设置镜像的方法见[网络与镜像](network.md)。

在「软件管理」选择已安装 fnm 的受管 Debian，点击「更新 fnm」。即使初装用的是内置版，更新仍从 GitHub 检查稳定版。若缺少 `curl`，更新前先通过 APT 补装。程序核对文件大小、摘要和实际版本后，才会替换实例共享的 `/usr/local/bin/fnm`。已安装同版或更高版本时保留原文件。

## 记住 Git HTTPS 凭据

新装 Git 时，wsl 管家默认给 Linux 日常账号设置 `git config --global credential.helper store`，保留已有凭据助手及特定网址的设置，保持 root 的凭据设置不变。首次访问仓库时仍需按 Git 提示登录。提交姓名和邮箱仅用于标识提交者。

**Git 会明文保存密码或令牌**，通常写入 `~/.git-credentials`，也可能使用 Git 配置目录中的凭据文件。请参阅 [Git 的文件选择规则](https://git-scm.com/docs/git-credential-store)，并保护好[实例备份](backup.md)。如需关闭，在向导中取消「记住 HTTPS 凭据」，或使用 `--git-credential-store off`。关闭时只移除 wsl 管家添加的助手配置，已经保存的凭据仍在磁盘上。

~~~powershell
.\wslctl-cli.exe configure --distro Debian-work --user dev --components git --git-credential-store on
~~~

## 部署 Gitea 服务

在「软件管理」勾选 **Gitea**，核对两个端口。默认仅绑定回环地址，网页入口为 `http://localhost:3000/`，Git SSH 端口为 `2222`，与 Debian 的 SSH 登录服务相互独立。可用 `--gitea-web-port` 和 `--gitea-ssh-port` 指定两个不同且空闲的端口，范围为 1 至 65535。部署后访问设置为只读。

第一条命令预览新建实例，第二条命令用于给已有受管实例补装仅本机访问的 Gitea。

~~~powershell
.\wslctl-cli.exe install --distro Debian-git --user dev --components gitea --dry-run
.\wslctl-cli.exe configure --distro Debian-work --user dev --components gitea --gitea-access local
~~~

wsl 管家按固定摘要核验 Gitea 29.0.0 的 Linux x64 镜像，启动 `wslctl-gitea` 容器，自动初始化 SQLite 并关闭公开注册。代码仓库与数据库持久保存在 `/var/lib/wslctl/gitea/data`，配置和密钥保存在 `/var/lib/wslctl/gitea/conf`。请限制这两个目录的访问权限。遇到同名容器、文件或端口冲突时，先核对现有服务。

### 首次登录

1. 确认网页地址可访问。局域网模式下先核验 HTTPS 证书。
2. 使用原 Windows 账号，在向导中选择「显示初始密码」，或在私密交互终端执行下方命令。两种方式合计**只能读取一次**。读取前，临时密码由 Windows DPAPI 保护。请避免终端录制和屏幕共享。
3. 使用 `wslctl-admin` 登录，按首次登录提示设置新密码。重复配置不会重置管理员密码。

~~~powershell
.\wslctl-cli.exe gitea initial-password --distro Debian-work
~~~

### 允许局域网访问

仅在可信网络中启用此选项。部署前填写客户端可访问的私网 IPv4 地址或能解析到该地址的域名，主机名中不要包含协议和端口。下例预览使用 HTTPS 端口 3443、SSH 端口 2223 的部署方案。

~~~powershell
.\wslctl-cli.exe install --distro Debian-git --user dev --components gitea --gitea-access lan --gitea-host git.lan --gitea-web-port 3443 --gitea-ssh-port 2223 --dry-run
~~~

局域网模式会在来宾全部 IPv4 接口上发布两个端口。请按照 [WSL 网络说明](https://learn.microsoft.com/zh-cn/windows/wsl/networking)检查网络，仅允许受信任的客户端通过防火墙。wsl 管家不会自动修改 Windows 网络设置。

- 使用 NAT 时，将 Windows 内网地址上的两个 TCP 端口转发到当前 WSL 地址。地址变更后复核转发规则。
- 使用镜像网络时，检查 Windows 和 Hyper-V 防火墙对这两个端口的入站规则。
- 从局域网另一台设备测试两个端口，将自签名 HTTPS 证书的 SHA-256 指纹与向导或来宾检查结果中的 `giteaFingerprint` 核对。指纹不符时立即停止。Windows 本机探测通过无法证明其他设备可以访问。

## 查看 APT 安装进度

下载、解包、配置时会显示正在处理的软件包或包组。失败时先查看提示中的包名。若 APT 无法定位具体归档，提示会列出本次请求的包组，并注明具体失败包未确认。

- 可选包获取失败时，可按提示重试、使用已核验的缓存、暂缓并继续，或暂停任务。勾选「本次同类错误自动暂缓」只在这次操作内生效，每次仍会重新检查能否暂缓。例如，Compose 缺包时仍可继续安装 Docker Engine。
- 暂缓某项后，依赖它的组件也会等待补装。暂缓 SSH 服务后，账号设置不会自动重装服务。稍后可回到「软件管理」补装。
- 只有在软件包尚未写入、包管理器检查通过时才能暂缓。必需包失败、签名异常、包管理器被锁定或状态不完整、解包或配置出错都会停止任务。请先按[修复与续装](recovery.md)排查。

结束时会汇总已恢复的软件包、暂缓的组件及受依赖阻塞的项目。对应 JSON 字段见[诊断说明](../reference/diagnostics.md)。

## 补装缺少的软件

在「软件管理」选择一个受管实例。使用兼容的旧版实例时，可按提示确认升级管理助手，或在核对目标后执行 `upgrade-agent --distro Debian-work --yes`。单独升级助手会保留原有 Git 和 Docker 设置。

核对已装、暂缓和新增项。已验证的组件保持选中，可单独修改 Git 凭据保存选项和 Docker 镜像源。按提示重新输入 Git 提交身份，使用 `check --distro Debian-work --profile base --user dev --json` 核验。

下载失败时可能提供已核验的离线资源。可以重试、暂缓符合条件的可选项或暂停任务。暂缓 fnm 会连带暂缓 Node.js 和 pnpm。在离线版中暂缓 Git 后使用内置 Oh My Zsh 需要单独确认，Git 插件会停用。更新 Oh My Zsh 失败时保留原版本。

退出码 `4` 表示部分完成。请查看 `componentResults` 和 `deferredComponents`，再回到软件管理补装。必需包、身份或完整性故障请先[排查后继续](recovery.md)。
