# 下载与安装

## 核对系统条件

使用 Windows 10 或 Windows 11 x64，内部版本至少为 19041，开启硬件虚拟化。系统盘和目标位置均需至少 4 GiB 可用空间，并为下载、软件和备份预留额外空间。首次安装需要联网。两个程序都内嵌 Linux 助手，运行时无需安装语言运行环境或使用 AI 服务。

## 核验发行版

1. 打开 GitHub、Gitee 或 CNB 上 wslctl 仓库的**发行版（Releases）**页面，选择目标版本。带 `alpha` 等预发布标识的版本用于测试。
2. 在同一平台、同一版本下载 `wslctl-<版本>-windows-x64.zip` 和 `SHA256SUMS`。选择构建附件，平台自动生成的源码压缩包只含源码。
3. 在 Windows 终端核对 ZIP 的完整摘要。以 0.1.0-rc.1 为例，先执行下方第一条命令。通过后解压到个人可控的固定目录，在该目录运行后两条命令，逐项按文件名对照摘要。
4. 来源无法确认或摘要不匹配时停止。首版未签名，验收请使用获授权且可恢复的独立测试机。

~~~powershell
certutil -hashfile wslctl-0.1.0-rc.1-windows-x64.zip SHA256
certutil -hashfile wslctl.exe SHA256
certutil -hashfile wslctl-cli.exe SHA256
~~~

摘要可确认文件与所选清单一致。还需核对发布账号、仓库和版本。提交问题时保留 `BUILD.txt` 便于查找对应构建。

## 启动程序

双击 `wslctl.exe` 打开向导。使用终端、标准输入、退出码或 JSON 时运行 `wslctl-cli.exe`。若分别下载了两个程序，核验后请放在同一目录，CLI 设置登录自启需调用同目录图形程序。

先做[环境检测](index.md)，在授权前了解[平台变更](platform.md)。以后移动程序前，请先完成待办并关闭各实例的登录自启，到新位置后再开启。
