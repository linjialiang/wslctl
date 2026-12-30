# Changelog

## 0.1.0-rc.2 — Unreleased

- New Git installations remember HTTPS credentials for the daily Linux account by default. The optional `store` helper saves credentials in plaintext. Existing helpers are preserved.
- Add optional Gitea on Docker with SQLite, local or LAN access, a one-time initial password and mandatory password change at first sign-in.
- Select Docker Hub, DaoCloud or 1ms per instance. Docker Hub remains the default. Compatible older instances retain their settings when upgrading the management helper.

## 0.1.0-rc.2 — 尚未发布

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
