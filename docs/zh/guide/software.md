# 软件与开发工具

受管 Debian 基础配置包括日常账号、`~/project`、sudo 组、systemd 和 WSL 默认用户。新账号密码初始锁定，如需密码可在发行版中交互设置。开户时可能重启所选实例。

## 选择组件

使用 `list --json` 查看准确的组件 ID、分组和推荐项。「本页推荐」等操作仅影响当前页签。向导首次默认不选额外软件。CLI 的 `--profile base` 和未指定组件的 `configure` 会采用完整基础计划。请选择实际需要的软件。

~~~powershell
.\wslctl-cli.exe list --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components zsh,eza --dry-run
.\wslctl-cli.exe install --distro Debian-work --user dev --components pnpm --dry-run
~~~

| 选项 | 影响 |
| --- | --- |
| Oh My Zsh | 自动带入 Git 和 Zsh。自动建议与语法高亮只依赖 Zsh |
| Git | 提示输入提交姓名与邮箱。自动化用 `--git-identity-stdin` 读取含 `name` 和 `email` 的单行 JSON |
| SSH | 安装服务。[Windows 登录密钥](ssh.md)需另行授权 |
| Compose 或 Buildx | 需要本地 Docker Engine。加入 docker 组意味着拥有相当于 root 的权限 |
| pnpm | 依赖 Node.js LTS，后者依赖 fnm |
| 完整升级 Debian | 最后执行。APT 先模拟，禁止自动移除软件包。后续步骤失败时保留已生效的变更 |

## 补装缺少的软件

在「软件管理」选择一个受管实例，核对已装、暂缓和新增项。已验证项目会被锁定，按提示重新输入 Git 提交身份。使用 `check --distro Debian-work --profile base --user dev --json` 核验。确定补装 Git 时，可执行 `configure --distro Debian-work --user dev --components git`，按提示操作。

下载失败时可能提供已核验的离线资源。可以重试、暂缓符合条件的可选项或暂停任务。暂缓 fnm 会连带暂缓 Node.js 和 pnpm。暂缓 Git 后使用内置 Oh My Zsh 需要单独确认，Git 插件会停用。更新 Oh My Zsh 失败时保留原版本。

退出码 `4` 表示部分完成。请查看 `componentResults` 和 `deferredComponents`，再回到软件管理补装。必需包、身份或完整性故障请先[排查后继续](recovery.md)。
