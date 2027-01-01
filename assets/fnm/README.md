# fnm 1.39.0 for Linux x64

wslctl-offline.exe embeds the upstream 3,360,953-byte fnm Linux archive for offline installation. The build helper verifies the original release against the digest in `catalog/base.json`. The offline executable includes the corresponding source and GPLv3 license below.

wslctl-offline.exe 为 Debian x86_64 内嵌 [Schniz/fnm v1.39.0 原始 Linux 压缩包](https://github.com/Schniz/fnm/releases/download/v1.39.0/fnm-linux.zip)，文件大小 3,360,953 字节。执行 `node scripts/ci/setup/resources.mjs` 将该文件恢复至 Git 忽略的构建路径。独立程序由其作者维护，许可证见同目录的 [GNU GPL v3](LICENSE)。随附 [v1.39.0 源码](fnm-v1.39.0-source.tar.gz)，其中含构建脚本与依赖锁定文件，来自[上游发布标签](https://codeload.github.com/Schniz/fnm/tar.gz/refs/tags/v1.39.0)。

- 原始安装包 SHA-256 为 `7807664f39d39fc518da1c35ba0181e4b3267603c4b1dedeb4b5fc6ae440a224`。
- 源码归档 SHA-256 为 `224081a677a02acd9f972885e824a98fa3843f5b778b28400ad5af97752f6127`。

维护时应使用上游正式发布的 Linux x64 安装包，核对发布元数据中的版本、文件名、大小及 SHA-256，再同步更新内置资源、源码、许可证、清单和测试。在线安装使用首次从官方获取并核验的版本。选择内置安装时只读取本地的 fnm 资源。离线版可独立选择内置 Node.js 和 pnpm。后续 fnm 更新从 GitHub 获取。
