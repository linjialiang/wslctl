# Oh My Zsh

wslctl-offline.exe embeds a reduced snapshot of the upstream revision linked below, distributed under the MIT license. The local `sha256` file identifies the embedded snapshot. Online installations track upstream HEAD.

上游 [ohmyzsh/ohmyzsh](https://github.com/ohmyzsh/ohmyzsh/tree/632ed7fc4db05c69070e0aae261a16c0401ce89a) 的默认分支为 master。本次浅克隆与固定归档对应提交 `632ed7fc4db05c69070e0aae261a16c0401ce89a`，遵循同目录 MIT 许可证。该提交仅用于内置版，在线版本跟随上游 HEAD。

[上游源码归档](https://codeload.github.com/ohmyzsh/ohmyzsh/tar.gz/632ed7fc4db05c69070e0aae261a16c0401ce89a) 的 SHA256 为 `f4c6bd0ab14232ca370b886cc0ea54e77d0500eb743de6c2cefa2082afb5b5e8`。去掉顶层目录，仅保留 LICENSE.txt、oh-my-zsh.sh、lib、tools、functions、completions 以及 plugins 下的 git、z、colored-man-pages。仅打包普通文件，去掉 Markdown 和 GIF。保留文件模式，归零时间、UID 和 GID。精简归档的 SHA256 见 sha256。更新快照时同步修改 catalog/base.json 的 ohmyzsh 提交，复核许可证并重新验证无 Git 的启动路径。
