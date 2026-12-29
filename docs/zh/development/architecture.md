# 架构设计

两个 Windows x64 程序共用 Rust 规划引擎，并分别内嵌为 x86-64 Linux musl 构建的静态程序。Windows 端负责待办与实例登记，Linux 助手在指定实例内执行有界请求。

## 模块职责

| Crate | 职责 |
| --- | --- |
| `wslctl-app` | Slint 向导、Clap 命令、输入校验、用户提示与 JSON 输出 |
| `wslctl-catalog` | 嵌入并校验 Windows 和 Debian 清单 |
| `wslctl-engine` | 核验目标和用户、展开依赖、排列计划顺序 |
| `wslctl-windows` | 检查系统能力、提权、控制 WSL，管理实例、密钥、网络和诊断 |
| `wslctl-storage` | 按账号串行写入、保存检查点并提交已验证的完成记录 |
| `wslctl-download` | HTTPS 传输和完整性核验 |
| `wslctl-protocol` | 双端版本协议、组件 ID、APT 状态和 SSH 请求 |
| `wslctl-agent` | 来宾账号、软件包、开发工具、服务配置和核验 |

## 部署状态

1. `Features` 和 `Runtime` 检查 Windows 功能及 WSL 运行时。中断时保存下一步。平台启用后，`Required` 执行更新，`Retry` 记录失败待重试，`Verify` 用于更新程序要求再次重启后的复核。
2. `Import` 复核实时发行版名称和全新目标。首次启动来宾前写入唯一注册 ID。若可能已注册，停止并核查后再考虑重试。
3. `Inspect` 确认登记、路径和 WSL 2，再读取 Debian 版本、代号和架构。续装进入 `Verify` 时再次核对身份。仅安装发行版的任务跳过来宾配置。
4. 受管 Debian 用 `Prepare` 预留账号并核对 UID、主目录和组。`Base` 验证默认登录并准备基础环境。`Configure` 部署所选组件和可选完整升级。`Check` 独立核验实际结果。
5. `Complete` 提交完成回执并清除待办。部分完成时保留暂缓项供以后补装。提交中断时需持账号锁核实记录。

## 存储与权限

Windows 数据根目录为 `%LOCALAPPDATA%\wslctl`。待办绑定 SID、程序版本、名称和目录，取得注册 ID 后立即记录，每次写入前复核。临时文件同步后以原子重命名方式提交。Git 临时身份使用当前用户的 DPAPI 保护，支持跨 UAC 和重启恢复。完成回执清除身份密文。

助手安装在 `/opt/wslctl-agent-<版本>`，使用前核对所有者、权限和 SHA-256。仅通过标准输入接收匹配的请求。只读检查禁止替换已安装的助手。Debian 端账号及 APT 数据放在 `/var/lib/wslctl`。APT 状态使用独立文件描述符 3，分别排空输出流，仅记录分类结果。

## 隔离与恢复

按注册 ID 和位置核实发行版，仅凭显示名称无法证明归属。管理端检查应用内部实例、关联原盘、受管回执和恢复登记。原地关联前先预留目录保护记录，并继续识别原产品的磁盘保护。执行删除前复核最新状态，批量操作逐项复核。

参阅[安全要求](security.md)、[诊断字段](../reference/diagnostics.md)与[验收场景](testing.md)。
