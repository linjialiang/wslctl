# 修复与续装

已经开始安装但遇到错误或中断时，选择「修复与续装」。如果还没安装，先用「安装前检查」确认系统是否满足条件。需要协助时，先「导出诊断」保留现场。

## 先保留任务

使用原 Windows 账号、原版本和原实例，保留程序原位置。重试前先保存快照并核对待办。

~~~powershell
.\wslctl-cli.exe recovery status --json
.\wslctl-cli.exe diagnostics --snapshot --json
.\wslctl-cli.exe instances --json
~~~

注册结果不明时，对照实例列表、目录和报告。避免使用同名实例重新安装。WSL DevKit 的旧安装任务请用原程序继续。

| 现象 | 下一步 |
| --- | --- |
| 平台提示必须更新 | 按[平台恢复](platform.md)处理，版本核验通过后再查列表 |
| 下载中断 | 检查[两侧网络](network.md)，按提示重试、选择已验证的离线资源、暂缓某个可选项或暂停 |
| 账号或目录无法确认 | 核对 SID、注册 ID 和原始路径。保留冲突的账号和文件 |
| `state.locked` 或 `state.changed` | 等待另一任务结束后刷新状态 |
| `state.version` 或 `state.corrupted` | 保留原始文件和报告。重置前先核对匹配的程序版本 |

## 检查 Debian

对于已经注册的待办实例，`recovery inspect-guest --distro Debian-work --json` 会启动实例，检查账号、锁、可用空间与 inode、APT 源、软件包审计及依赖。运行前请核对目标。

若上次任务显示部分完成，核对 `packageResults` 中的失败包、目标包组和原因，再到[软件管理](software.md)补装待处理组件。暂缓选择只对当次任务生效，补装时会重新检查。选择内置资源的待办请使用原离线图形版继续。

遇到 `base.apt.interrupted` 或 `ca-certificates` 故障，查看 `guestHealth.caPackageState`、`auditClean` 和 `aptResult`。即使证书文件存在，包配置事务仍可能没有完成。等待锁释放，安全腾出空间并核对模拟结果。请先备份，再确认工具提供的修复。禁止删除锁或绕过签名检查。确认软件包状态为 `installed`、审计干净、依赖检查通过后，以 `resume --yes` 继续原任务。

账号尚未绑定时发生冲突，可按提示改名或跳过。跳过会保留发行版。独立执行 `configure` 中断后，使用原账号和参数再次执行。

## 放弃待办

先用 `recovery reset --dry-run` 预览。明确批准后，`recovery reset --yes` 仅隔离待办记录，保留实例、备份和完成登记。[卸载发行版](backup.md)需另行决定。
