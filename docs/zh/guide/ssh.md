# SSH 密钥

刚注册的发行版请先在普通 Windows 终端运行 `wsl.exe -d Ubuntu-lab`，完成首次账号设置。受管 Debian 如需运行服务器，请先选装并核验 SSH 组件。单独授权密钥不会调整服务和防火墙规则。

## 授权公钥

1. 在「我的实例」中选择目标，打开「SSH 密钥」并检查账号。检查会启动所选 WSL 2 实例并读取默认用户和 UID。
2. 核对账号后选择创建或复用密钥。新建的 Ed25519 密钥可设置口令。留空时私钥以未加密形式保存。
3. 核对公钥指纹和授权结果。请分别检查服务监听和实际连接。端口未知可能是无法读取进程信息。

~~~powershell
.\wslctl-cli.exe ssh-keys --distro Ubuntu-lab --json
.\wslctl-cli.exe ssh-keys --distro Ubuntu-lab --apply --yes --json
~~~

第二条命令经明确授权后写入公钥。新建密钥时可在向导中输入口令，或加 `--passphrase-stdin` 从安全管道提供非空单行口令。仅在单独批准管理 root 身份时，才给两条命令同时加 `--root`。服务器策略仍可能禁止 root 登录。

## 保管密钥

按 WSL 注册 ID 和 Linux UID 分开存放密钥。UID 1000 用户的示例路径是 `%USERPROFILE%\.ssh\key\wslctl\<GUID>\uid-1000\id_ed25519`。同目录的 `.pub` 文件为公钥。请保护私钥、`binding` 绑定文件、用户配置目录与挂载的 Windows 磁盘。CLI 原始输出可能包含个人信息。恢复磁盘后请检查盘中已有的公钥授权。

遇到 `ssh.account` 时核对首次初始化和默认登录。遇到 `ssh.key` 或 `ssh.conflict` 时保留文件，核对 Windows 权限、Linux 归属、`.ssh`（0700）和 `authorized_keys`（0600）权限。链接或异常条目需查明原因后再重试。
