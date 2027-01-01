# 安装发行版

[WSL 平台](platform.md)就绪后刷新在线列表。核对 **NAME** 列中的准确名称，即使只有一项 Debian 也需确认。查询失败、结果为空或超时时，请先解决查询问题。

## 名称与位置

`--distribution` 指微软在线发行版名，`--distro` 指本地实例名。新名称需未被占用，长度 1–64 个 ASCII 字符，可用英文字母、数字、点、连字符和下划线。以字母或数字开头，避免点结尾、设备名称和受保护应用名称。新建 Debian 时可以自动生成名称。要复现预览，请显式指定名称。

选择本地固定磁盘，使用空目录或新目录。避开目录链接和已有实例位置。受管 Debian 的 `--install-location` 是完整目录，原生安装的 `--root` 是父目录。可从「设置」更改新任务的安装根目录。默认受管位置为 `%LOCALAPPDATA%\wslctl\instances\<实例名>`。

## 选择一个计划预览

~~~powershell
.\wslctl-cli.exe online --json
.\wslctl-cli.exe install --distribution Debian --distro Debian-work --install-location D:\WSL\Debian-work --user dev --components none --dry-run
.\wslctl-cli.exe install --distribution Debian --distro Debian-min --windows-only --dry-run
.\wslctl-cli.exe install-native --distribution Ubuntu --distro Ubuntu-lab --root D:\WSL --dry-run
~~~

- **受管 Debian** 创建 WSL 2 实例，核验注册信息、架构和实际发行版本。Debian 13 对应 trixie，其他受支持版本需另行确认。核对账号、[APT 软件源](network.md)和[组件](software.md)。`--components none` 仍会准备必需的基础环境。
- **仅安装发行版** 跳过账号和软件配置。首次启动时发行版可能提示创建用户。
- **其他发行版** 使用 WSL 原生安装。这些实例按外部实例管理。完成发行版初始化后，可手动[创建账号、设置密码与密钥并配置 SSH](ssh.md)，跳过 Debian 专属的开发工具和镜像配置。

核对后，仅将所选命令的 `--dry-run` 改成 `--yes`。完成后通过 `instances --json` 查看结果。若可能已注册，请先[检查待办任务](recovery.md)再考虑重试。

## 向导中的账号与 SSH

配置受管 Debian 时填写默认用户名。其他日常用户可用逗号分隔。向导为新用户生成随机密码，保留现有密码。可以单独勾选为 root 生成本地密码。**启用 SSH 快捷登录** 默认开启，在受支持的发行版中设置密钥及别名。默认端口为 22，冲突时请另选空闲端口。root 的 SSH 登录仅使用密钥。注册后如需先完成发行版初始化，请在普通终端运行 `wsl.exe -d Ubuntu-lab`，将名称替换为目标实例，按提示操作后回到「账号管理」。

完成页列出账号、密钥路径和登录命令，例如 `ssh debian-work-dev`。只显示本次设置的密码，已有密码无法反查。请先逐项复制、复制全部或导出 CSV，核对后点击 **我知道了**。中断后可在「我的实例」查看尚未确认的凭据。确认后临时凭据会被清除。

**CSV 包含明文密码。** 保存到仅限自己访问的位置。导出不会包含私钥内容和密钥口令。以 `base64:` 开头的字段使用可逆编码防止电子表格执行公式。CLI 安装通过[账号管理命令](ssh.md)独立配置用户、密码和密钥。
