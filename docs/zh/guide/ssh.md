# 账号与 SSH 登录

## 管理本地账号

受管 Debian 可在安装时创建日常用户。其他发行版安装后先完成初始化，再到「账号管理」手动创建用户、设置密码和密钥，按需配置 SSH 服务。其他发行版不自动部署 Debian 开发环境。

在「我的实例」中选择 **管理 → 账号管理**。读取已停止实例前需要确认启动。列表显示 root 和已核验的本地日常用户，包括已禁用交互登录的用户。日常用户 UID 从 1000 起，保留系统账号除外。即使在终端里创建了新账号，也可以刷新列表获取实际的 UID、Shell 和密码状态。

- 选择 **创建用户**，输入未使用的用户名，选择实例内可用的 Shell。新增账号初始禁用密码，不自动加入 sudo 或 docker 组。
- 选择 **编辑** 可重置密码、刷新随机密码、手动设置密码和管理密钥。**清除密码** 禁用密码认证，保留已有密钥授权。原密码不可读取。
- 日常用户可更换 Shell。选用 `false` 或 `nologin` 会阻止交互登录。补装 Zsh 时保留明确选择的 Shell。
- **设为默认用户** 更改此实例的登录账号。需要时重启目标实例使设置生效。切换前确认受管主账号及权限的变化。若需更换 Windows 默认打开的发行版，请使用[默认实例](instances.md)。
- 删除前先切换默认用户、停止该用户的进程，再输入准确的用户名确认。保留原主目录。root 不可删除。

~~~powershell
.\wslctl-cli.exe accounts list --distro Debian-work --json
.\wslctl-cli.exe accounts create --distro Debian-work --user alice --shell /bin/bash --yes
~~~

再次列出用户，核对 UID。下列命令仅在目标 UID 确为 1001 且所选 Shell 存在时适用。

~~~powershell
.\wslctl-cli.exe accounts shell --distro Debian-work --uid 1001 --shell /bin/zsh --yes
.\wslctl-cli.exe accounts default --distro Debian-work --uid 1001 --yes
~~~

设置密码时使用向导，或通过安全管道为 `accounts password` 提供单行密码，指定 `--distro`、`--uid`、`--password-stdin` 和 `--yes`。禁止将凭据放入命令参数。禁用密码使用 `accounts disable-password`。删除使用 `accounts delete`，额外提供 `--confirm-user` 和目标用户名。

## 单独设置 Debian 用户镜像

在「账号管理」中选择 root 或目标日常用户，进入「编辑 → 用户镜像」。分别选择 Node.js 发行文件来源和 pnpm 注册表，重新打开终端生效。程序核对 UID、用户名和主目录，只为该用户加载 `FNM_NODE_DIST_MIRROR` 和 `pnpm_config_registry`。恢复官方源只移除 wsl 管家管理的对应设置，不改其他账号、npm、`.npmrc` 或代理。

## 使用快捷登录

受管 Debian 新装向导默认勾选 **启用 SSH 快捷登录**。也可在账号管理中选择 **配置 SSH**。默认端口为 `22`。每个实例使用独立端口，所有账号共享该实例端口。端口占用时请另选可用端口，例如 `2201`，避开 Gitea 及 Windows 服务端口。

自动配置要求 WSL 2 实例已完成初始化，且 `systemd` 是 PID 1。可在实例内运行 `cat /proc/1/comm` 确认。是否支持取决于当前实例的服务和软件包。

- Debian、Ubuntu 等提供 `apt-get` 的系统缺少依赖时，安装 `openssh-server` 和 `iproute2`。手动配置 SSH 时使用实例现有软件源，依赖安装失败会显示包名或目标包组，修复后请重试。
- Fedora 等提供 `dnf` 的系统缺少依赖时，安装 `openssh-server` 和 `iproute`。
- 使用其他包管理器的发行版需先自行安装 `sshd` 和 `ss`。服务必须支持 `ssh.service` 或 `sshd.service`，且 OpenSSH 必须读取 `/etc/ssh/sshd_config.d/00-wslctl.conf`。

确认后会启用并重启服务，检查实际生效的配置及单一监听端口。root 的 SSH 登录仅允许密钥认证。工具不会额外放宽防火墙规则。可从 Windows 终端连接已启动的实例，例如：

~~~powershell
ssh debian-work-dev
ssh debian-work-root
~~~

别名使用小写的 `实例名-用户名`。查看实际 SSH 端口、主机验证和授权状态。单独绑定公钥不会启动 SSH 服务。若服务可用但 Windows 验证失败，检查 Windows OpenSSH 客户端、WSL 本机端口转发和防火墙规则。主机身份发生变化时先核实目标，不要关闭主机密钥检查。

## 授权与重置密钥

- **创建密钥并授权** 生成 Ed25519 密钥。勾选使用密钥口令可保护新私钥。留空时私钥以未加密形式存储。
- 可复用已有受管密钥，或选择已有的 `.pub` 文件授权。外部私钥由你保管，确保 Windows SSH 客户端可以通过代理等方式使用对应的私钥。
- **重置密钥** 会替换原有的受管密钥，并同步更新授权及别名。**清除密钥** 移除受管授权和别名，默认保留本机密钥文件。仅在确实不再需要时勾选删除受管密钥对。外部文件和手写配置保留。
- 受管私钥路径示例为 `%USERPROFILE%\.ssh\key\wslctl\<GUID>\uid-1000\id_ed25519`，同目录的 `.pub` 文件为公钥。保护好私钥、绑定记录、Windows 用户目录及备份。遇到归属冲突时，保留原文件并检查 Windows 权限、Linux 账号、`.ssh`（0700）和 `authorized_keys`（0600）。

~~~powershell
.\wslctl-cli.exe accounts ssh --distro Debian-work --port 22 --yes
.\wslctl-cli.exe ssh-keys --distro Debian-work --uid 1000 --json
.\wslctl-cli.exe ssh-keys --distro Debian-work --uid 1000 --apply --yes
~~~

新密钥可加 `--passphrase-stdin` 通过安全管道提供非空口令。使用 `--rotate` 重置、`--bind C:\keys\alice.pub` 绑定公钥、`--clear` 清除授权，写入时均需 `--yes`。仅在明确管理 root 身份时选择 `--root` 或 UID 0。

## 中断后如何恢复

打开 **账号管理 → 刷新列表**，找到对应 UID。也可运行 `accounts list --distro Debian-work --json` 核对状态。

- **未完成**（`pendingKey` 为 `true`）表示上次密钥操作尚未完成，即使公钥已经写入也需要处理。选择 **编辑 → 重试密钥操作**，核对 UID、公钥指纹和路径后确认。重试沿用原密钥及口令。CLI 的 `pendingAction` 值 `authorize`、`rotate`、`bind` 分别对应 `--apply`、`--rotate`、`--bind 原公钥路径`。外部公钥的路径和内容须与上次一致。
- 要取消未完成的操作，选择 **清除密钥**。即使外部公钥尚未写入也可以清除。该操作撤销此账号由工具维护的授权和别名，保留外部文件。再按需重新绑定。
- **需核实**（存在 `keyIssue`）会暂停对应 UID 的修改。遇到 `accounts.config` 时，先备份 Windows 用户的 `.ssh/config`，检查同名 Host 和旧实例留下的配置段。其他身份异常请核对用户名、UID、主目录和受管密钥目录的归属及权限。保留原文件，确认无误后刷新。其余正常用户可继续管理。
- 安装向导若提示创建用户时中断，工具无法确认同名账号的归属，不会自动设置密码或授权。先保存其他凭据并确认关闭，再核对 UID 和主目录，手动重置密码并配置密钥。即使勾选了生成 root 本地密码，也只在密码已锁定或为空时生成。已有密码或状态未知时需手动重置。
