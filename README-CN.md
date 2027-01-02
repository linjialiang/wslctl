# wsl 管家（wslctl）

[English](README.md) · [使用指南](docs/zh/guide/index.md) · [命令行参考](docs/zh/reference/cli.md) · [从源码构建](docs/zh/development/index.md)

使用 Windows x64 图形向导或命令行管理 Linux 子系统。可以安装 WSL、创建受管 Debian 开发环境、安装其他发行版或重新关联已备份的 WSL 2 磁盘。各实例可单独管理软件、登录自启、用户、SSH 快捷登录和备份。

## 下载与校验

在 GitHub、Gitee 或 CNB 的 wslctl 仓库打开**发行版（Releases）**。候选版在预发布列表中。按需下载程序，以及**同一平台、同一版本**的 `README.md` 和 `SHA256SUMS`。平台自动生成的源码包仅用于获取源码。

| 文件 | 用途 |
| --- | --- |
| `wslctl.exe` | 精简图形版，在线安装开发工具 |
| `wslctl-offline.exe` | 离线图形版，内置 fnm、Oh My Zsh、Node.js 长期支持版和 pnpm，可分别选用 |
| `wslctl-cli.exe` | 精简命令行版，支持自动化、标准输入、退出码与 JSON |

在下载目录打开 PowerShell，按文件名逐一对照 `SHA256SUMS` 中的完整摘要。这些程序未签名，请先核对发布账号、仓库和标签。来源不明或摘要不符时停止。

~~~powershell
Get-FileHash .\wslctl*.exe, .\README.md -Algorithm SHA256
~~~

用命令行设置登录自启需在同目录保留一个图形版。离线图形版使用另行下载的 WSL 安装包。启用 Windows 功能、获取发行版、安装 APT 依赖和拉取容器镜像仍可能需要网络。

## WSL 运行时

将原名不变的双架构包或 x64 MSI 放在 `wslctl-offline.exe` 同目录，或在[安装第 2 步](docs/zh/guide/platform.md)浏览选择。

只需选择一个与设备匹配的包。下表链接指向离线版可核验的微软原始文件，摘要见发布附件 `README.md`。查看后续版本请访问[微软 WSL 最新正式版](https://github.com/microsoft/WSL/releases/latest)。

| 下载微软官方安装包 | 适用设备与用法 |
| --- | --- |
| [x64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.x64.msi) | Intel 或 AMD 的 x64 Windows。只需要在本机安装时，下载这个文件更小 |
| [ARM64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.arm64.msi) | Windows on Arm 设备手动安装。wsl 管家程序只支持 Windows x64 |
| [x64 + ARM64 MSIXBundle](https://github.com/microsoft/WSL/releases/download/3.0.5/Microsoft.WSL_3.0.5.0_x64_ARM64.msixbundle) | 两种架构共用的安装包，适合跨设备保留一份。wsl 管家只使用其中的 x64 安装程序 |

## 首次使用

准备 Windows 10/11 x64（内部版本 19041 及以上）、硬件虚拟化、网络连接和至少 4 GiB 目标磁盘空间。变更 Windows 功能前请保存工作，启用功能与更新平台可能需要管理员授权和重启。

1. 双击选定的图形程序，在右上角的语言下拉菜单中选择**简体中文**。向导会为当前 Windows 账号保存语言选择。
2. 在左侧栏选择**安装前检查**。按向导依次启用 Windows 功能、确认或更新 WSL 运行时、选择发行版，最后配置 Debian 开发环境。
3. 在**设置**中核对安装根目录、备份目录、代理及下载源。点击标题栏的网络按钮，查看或切换 [WSL 2 网络模式](docs/zh/guide/instances.md)。
4. 创建受管 Debian 时，核对 Linux 账号、软件源和组件后确认。重启续装期间请保留程序原位置。
5. 设置[账号和 SSH 快捷登录](docs/zh/guide/ssh.md)。默认使用端口 22，多实例请分别选择可用端口。确认安装完成前请妥善保存一次性账号信息，导出的 CSV 含明文密码。

新装 Git 时，日常账号默认以**明文**保存 HTTPS 凭据，可取消此选项。需要自建代码服务时，单独勾选 [Gitea](docs/zh/guide/software.md)，向导会自动带入本地 Docker Engine。[Docker Hub](docs/zh/guide/network.md) 默认使用官方源，也可选择「国内镜像」，为指定实例一次配置 DaoCloud、1ms 和轩辕三个镜像站。

自动化使用 `wslctl-cli.exe`。每次运行默认为英文，可单独指定中文。先进行只读检测和预览。

~~~powershell
.\wslctl-cli.exe doctor --json
.\wslctl-cli.exe install --distribution Debian --distro Debian-work --windows-only --dry-run
.\wslctl-cli.exe --lang zh-CN --help
~~~

[安装与重启](docs/zh/guide/installation.md) · [修复与续装](docs/zh/guide/recovery.md) · [备份与卸载](docs/zh/guide/backup.md)

## 项目说明

wsl 管家从 WSL DevKit 独立开发。已有 DevKit 实例继续由原程序管理。用户反馈 Windows 11 LTSC 安装成功的是该旧版，wsl 管家另按[验收流程](docs/zh/development/testing.md)验证。

[参与开发](AGENTS-CN.md) · [版本发布](docs/zh/ci/release.md) · [变更记录](CHANGELOG.md)

本项目由地上马开发。感谢乐乐无偿提供大模型调用额度（Token），感谢龙港市产业OPC创客社区提供服务器和办公场所，也感谢每一位参与测试和反馈的用户。

## 开源协议

wsl 管家采用 [MIT 许可证](LICENSE.txt)。第三方组件沿用各自的许可证。
