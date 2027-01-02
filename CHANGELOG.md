# Changelog

## 0.1.0-rc.11 — Unreleased / 尚未发布

- Docker Hub now offers the official registry or a group of three mirrors in China. The speed test shows how many sites responded with valid samples and the fastest transfer rate. Installed instances and pending tasks retain their recorded source.
- The WSL proxy hides the host and port fields when following the host connection. The Node.js and pnpm rows stay connected to fnm when the settings window grows.
- Docker Hub 可选「官方」或「国内镜像」。国内镜像一次配置 DaoCloud、1ms 和轩辕，测速显示可用站点数和最快速度。已装实例及未完成任务保留原来源。
- WSL 代理选择「跟随宿主机」时隐藏主机和端口输入框。放大设置窗口后，Node.js 和 pnpm 行间距保持紧凑，与 fnm 的连线保持完整。

## 0.1.0-rc.10 — Unreleased / 尚未发布

- Choose a lightweight GUI, an offline GUI with four developer tools, or the lightweight CLI. Releases include setup instructions and SHA-256 checksums. The offline GUI can verify a separate Microsoft WSL installer.
- The four-step installer separates Windows features from the WSL update. The GUI backs up, restores and removes one instance at a time. Restore reads previous backups and checks for name conflicts.
- Test sources in parallel and change Node.js and pnpm mirrors per Debian account. APT reports package progress, identifies failures when possible and lets you defer eligible optional packages.
- 发布附件为精简图形版、内置四款工具的离线图形版、精简命令行版、使用说明和 SHA-256 校验清单。离线图形版支持核验单独下载的微软 WSL 安装包。
- 四步向导分别处理 Windows 功能与 WSL 运行时更新。图形界面改为逐个备份、恢复和卸载。恢复时兼容旧备份并检查实例重名。
- 下载源可并行测速。Debian 可为单个账号切换 Node.js 和 pnpm 镜像。APT 显示软件包进度、可识别的失败包和补装清单，符合条件的可选包允许暂缓。

## 0.1.0-rc.9 — Unreleased / 尚未发布

- All WSL network modes allow installation, updates and removal. Auto prefers Mirrored and displays the mode WSL actually uses after fallback.
- Start or stop an instance in Manage, or restart the confirmed running instances together. The main pane resizes with the window. F11 toggles full screen and Esc exits it.
- Configure task-specific HTTP, HTTPS, SOCKS4 or SOCKS5 proxies and test mirrors from this PC or a running instance.
- 所有 WSL 网络模式均可安装、更新和卸载。自动模式首选 Mirrored，WSL 回退后显示实际模式。
- 启停操作移入「管理」，支持一键重启已确认的运行中实例。主内容区随窗口缩放，F11 切换全屏，Esc 退出全屏。
- 工具任务支持 HTTP、HTTPS、SOCKS V4 和 SOCKS V5 代理，可从本机或运行中的实例测速并比较镜像。

## 0.1.0-rc.8 — Unreleased / 尚未发布

- Choose a [WSL 2 network mode](docs/guide/instances.md) and check the active mode. Auto prefers Mirrored on supported systems and selects NAT otherwise.
- 支持切换 [WSL 2 网络模式](docs/zh/guide/instances.md)并查看实际生效的模式。自动推荐优先选择 Mirrored，不支持时选用 NAT。

## 0.1.0-rc.7 — Unreleased / 尚未发布

- Check WSL 2 networking on startup and before changes. Keep viewing and backups available when NAT cannot be confirmed. Manage directories, proxies and mirror tests in Settings.
- Manage local users, shells, passwords, SSH ports, keys and aliases per instance. Save the one-time installation summary before acknowledging it.
- 启动与变更前检查 WSL 2 网络模式。非 NAT 模式下保留查看与备份。目录、代理和镜像测速集中到设置。
- 按实例管理本地账号、Shell、密码、SSH 端口、密钥和别名。安装后可复制或导出一次性凭据。

## 0.1.0-rc.6 — Unreleased

- Select the default WSL distribution in [My instances](docs/guide/instances.md) or with `set-default --distro <name>`. The change preserves running sessions and sign-in settings.
- Request 2 CPU cores and 4 GiB of memory for both Gitee builds. Warn when the container reports a lower quota.

## 0.1.0-rc.6 — 尚未发布

- 在[我的实例](docs/zh/guide/instances.md)中或通过 `set-default --distro <名称>` 切换默认 WSL 实例，保留现有会话和登录自启设置。
- Gitee 发布与 PR 验证任务默认申请 2 核 CPU 和 4 GiB 内存。检测到容器配额不足时输出警告。

## 0.1.0-rc.5 — English

- Show why a registration blocks full WSL removal. Use Uninstall or the [`cleanup-stale` command](docs/guide/backup.md) to review and unregister a stopped instance whose installation folder was deleted.
- Keep linked disks and inaccessible locations protected. After verifying removal, clear the instance's wslctl startup entry and archive any matching installation or restore record.

## 0.1.0-rc.5 — 简体中文

- 卸载管理列出阻止彻底卸载 WSL 的实例及原因。安装目录已删除且实例已停止时，可在界面或通过 [`cleanup-stale` 命令](docs/zh/guide/backup.md)逐个核对并清理失效注册。
- 继续保护关联原盘和无法访问的目录。核实注销成功后，清理该实例的 wslctl 自启动项并归档匹配的安装或恢复回执。

## 0.1.0-rc.4 — English

- Advance the RC when a commit changes a release workflow, build script or bundled CI dependency. Explain skipped releases when another commit uses the same RC.
- Prefer domestic mirrors on Gitee and verify the bundled fnm archive offline to avoid GitHub download timeouts.

## 0.1.0-rc.4 — 简体中文

- 修改发布流水线、构建脚本或内置构建依赖时自动递增 RC。若新提交沿用旧 RC，发布日志会提示跳过原因和处理方法。
- Gitee 优先使用国内镜像，离线校验仓库内的 fnm 归档，避免从 GitHub 下载超时。

## 0.1.0-rc.3 — English

- Align the Reports button with the other installer actions and keep its click area within the footer.
- Read the Gitee publishing token from the encrypted common variable and supply the repository path in the workflow.
- Increment the release candidate number at commit time. Promote an accepted candidate to a stable release with the [release command](docs/ci/release.md).
- Keep completed rc.2 installations and diagnostic snapshots accessible after upgrading.

## 0.1.0-rc.3 — 简体中文

- 修复安装实例页的诊断报告按钮高度和点击范围。
- Gitee 发布流水线从加密通用变量读取令牌，并在配置中提供默认仓库路径。
- 提交代码时自动递增 RC 序号。验收通过后可用[发布命令](docs/zh/ci/release.md)转为正式版。
- 升级后仍能管理 rc.2 已安装的实例和读取旧版诊断快照。

## 0.1.0-rc.2 — English

- New Git installations remember HTTPS credentials for the daily Linux account by default. The optional `store` helper saves credentials in plaintext. Existing helpers are preserved.
- Add optional Gitea on Docker with SQLite, local or LAN access, a one-time initial password and mandatory password change at first sign-in.
- Select Docker Hub, DaoCloud or 1ms per instance. Docker Hub remains the default. Compatible older instances retain their settings when upgrading the management helper.

## 0.1.0-rc.2 — 简体中文

- 新装 Git 时，日常 Linux 账号默认记住 HTTPS 凭据。可关闭明文保存凭据的 `store` 助手，保留用户已有的助手设置。
- 可选装基于 Docker 和 SQLite 的 Gitea，支持本机或局域网访问，初始密码仅显示一次，首次登录必须改密。
- 按实例选择 Docker Hub 官方源、DaoCloud 或 1ms，默认使用官方源。兼容旧实例升级管理助手时保留已有设置。

## 0.1.0-rc.1 — English

- Start wslctl from WSL DevKit 3.0.0-alpha.26, with an independent account data directory and new executable names.
- Add English and Simplified Chinese to the wizard, CLI and VitePress handbook.
- GitHub, Gitee and CNB now create a version tag after a successful `main` build and publish both Windows x64 executables, a ZIP and SHA256SUMS. Gitea stores source.

## 0.1.0-rc.1 — 简体中文

- 从 WSL DevKit 3.0.0-alpha.26 独立建项，更换程序名称，为当前账号使用独立的数据目录。
- 图形向导、命令行和 VitePress 手册提供英文与简体中文。
- GitHub、Gitee 和 CNB 在 `main` 构建成功后自动创建版本标签，发布两个 Windows x64 程序、ZIP 和 SHA256SUMS。Gitea 仅托管源码。
