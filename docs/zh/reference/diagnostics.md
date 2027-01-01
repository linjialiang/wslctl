# 诊断报告与退出码

~~~powershell
.\wslctl-cli.exe diagnostics --snapshot --json
.\wslctl-cli.exe diagnostics --json
~~~

第一条导出已保存的进度，不调用 WSL 或 DISM。第二条采集当前宿主机、虚拟化、运行时和匿名实例数据。两条命令都会在当前 Windows 账号下生成报告文件。请求协助时请提供构建版本、相关操作、阶段和错误码。分享前核对报告及路径，禁止发送密钥、原始任务目录、未脱敏日志或发行版备份。

## 判断结果

| 退出码 | 含义 | 操作 |
| --- | --- | --- |
| 0 | 请求完成 | 核对操作范围和具体检测结果 |
| 1 | 操作失败 | 查看 `stage` 和 `errorCode`，保留现场 |
| 2 | 参数、授权错误或请求不支持 | 核对语言选项和子命令帮助 |
| 3 | 需要重启 | 重启并登录原账号，按[平台恢复](../guide/platform.md)继续 |
| 4 | 部分完成 | 查 `componentResults` 和 `packageResults`，补装缺少的组件 |
| 130 | 用户取消或请求中断 | 重试前确认最后完成的步骤 |

结合 `ok`、`code` 和 `rebootRequired` 判断。管理命令的结果位于 `management`，批量操作逐项检查 `management.results`。宿主诊断查看 `windows.runtimeAction` 与 `windows.runtime`，平台预览查看 `management.runtimeAction`。

## 定位失败步骤

- 在 `installation.json` 中按操作和用时查找记录。在线列表失败时，先核对 `runtimeUpdateExitCode`、`runtimeUpdateVerified` 和 `runtimeVersion`。
- 可选软件请检查传输来源、最后一次尝试和组件结果。仅凭进度事件无法判断安装完成。
- 安装或配置结束时，命令行 JSON 的 `windows.packageResults` 和 `installation.json` 的 `packageResults` 汇总 APT 异常。检查 `component`、`phase`、`reason` 与 `status`，其中 `recovered` 表示重试后已恢复。`failedPackage` 为空时表示未能确认具体失败包。`targets` 只列出请求的软件包，可能包含成功项。
- `componentResults` 记录各组件的最终状态。`deferredComponents` 列出待补装项，`blockedComponents` 列出依赖未满足的组件，具体依赖见对应行的 `blockedBy`。
- APT 故障请核对 `aptResult.phase`、已知失败包以及 APT、dpkg 和脚本的各自退出码。通过 `guestHealth` 查看空间、包状态、依赖检查及审计。
- 在 `recovery.json` 对照当前任务状态与历史事件。缺少证据时按未验证处理。参阅[恢复操作](../guide/recovery.md)。
