# wsl 管家（wslctl）

[English](README.md) · [使用指南](docs/zh/guide/index.md) · [命令行参考](docs/zh/reference/cli.md) · [从源码构建](docs/zh/development/index.md)

使用 Windows x64 图形向导或命令行管理 Linux 子系统。可以安装 WSL、创建受管 Debian 开发环境、安装其他发行版或重新关联已备份的 WSL 2 磁盘。各实例可单独管理软件、登录自启、用户、SSH 快捷登录和备份。

## 下载与校验

在 GitHub、Gitee 或 CNB 的 wslctl 仓库中打开**发行版（Releases）**，试用候选版时，请在预发布列表中查找对应标签。从同一发行版下载 `wslctl-<版本>-windows-x64.zip` 和 `SHA256SUMS`。建议使用完整 ZIP。用命令行设置登录自启时，两个程序需放在同一目录。局域网 Gitea 仅托管源码。

在下载目录运行第一条命令，确认 ZIP 的摘要与清单一致后再解压。进入解压目录运行后两条，逐一核对程序摘要。任何摘要不匹配时请停止。请核对发行说明中的签名状态。

~~~powershell
$archive = Read-Host "ZIP"
certutil -hashfile "$archive" SHA256
certutil -hashfile wslctl.exe SHA256
certutil -hashfile wslctl-cli.exe SHA256
~~~

## 首次使用

准备 Windows 10/11 x64（内部版本 19041 及以上）、硬件虚拟化、网络连接和至少 4 GiB 目标磁盘空间。变更 Windows 功能前请保存工作，启用功能与更新平台可能需要管理员授权和重启。

1. 双击 `wslctl.exe`，在右上角的语言下拉菜单中选择**简体中文**。向导会为当前 Windows 账号保存语言选择。
2. 在左侧栏选择**安装前检查**。按提示准备 WSL 平台，再选择发行版、未使用的名称和本地目录。
3. 在**设置**中核对安装根目录、备份目录、代理及下载源。点击标题栏的网络按钮，查看或切换 [WSL 2 网络模式](docs/zh/guide/instances.md)。
4. 创建受管 Debian 时，核对 Linux 账号、软件源和组件后确认。重启续装期间请保留程序原位置。
5. 设置[账号和 SSH 快捷登录](docs/zh/guide/ssh.md)。默认使用端口 22，多实例请分别选择可用端口。确认安装完成前请妥善保存一次性账号信息，导出的 CSV 含明文密码。

新装 Git 时，日常账号默认以**明文**保存 HTTPS 凭据，可取消此选项。需要自建代码服务时，单独勾选 [Gitea](docs/zh/guide/software.md)，向导会自动带入本地 Docker Engine。[Docker Hub 镜像源](docs/zh/guide/network.md)默认使用官方源，各实例也可单独选择 DaoCloud 或 1ms。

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
