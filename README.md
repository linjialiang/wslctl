# wslctl

[简体中文](README-CN.md) · [User guide](docs/guide/index.md) · [CLI reference](docs/reference/cli.md) · [Build from source](docs/development/index.md)

Manage Windows Subsystem for Linux from a Windows x64 wizard or the command line. Install WSL, create a managed Debian development environment, register another distribution, or reconnect a backed-up WSL 2 disk. Manage each instance's software, startup, users, SSH access and backups separately.

## Download and verify

Open **Releases** in the wslctl repository on GitHub, Gitee or CNB. Release candidates appear under prereleases. Download the programs you need, `README.md` and `SHA256SUMS` from **one release on one platform**. The platform’s source snapshots contain source code.

| File | Use |
| --- | --- |
| `wslctl.exe` | Lightweight wizard for online developer tool installation |
| `wslctl-offline.exe` | Wizard with selectable bundled copies of fnm, Oh My Zsh, Node.js LTS and pnpm |
| `wslctl-cli.exe` | Lightweight CLI for automation, standard input, exit codes and JSON |

Open PowerShell in the download folder and compare each complete digest to its filename in `SHA256SUMS`. The programs are unsigned. Verify the publishing account, repository and tag. Stop if you cannot confirm the source or a digest differs.

~~~powershell
Get-FileHash .\wslctl*.exe, .\README.md -Algorithm SHA256
~~~

Keep either GUI next to the CLI to configure sign-in startup. The offline GUI uses a separately downloaded WSL installer. Windows features, distribution downloads, APT dependencies and container images may still require a connection.

## WSL runtime

Place the original bundle or x64 MSI next to `wslctl-offline.exe` without renaming it, or browse for it in [step 2](docs/guide/platform.md).

Choose one matching package. These links point to the original files pinned for offline verification. The release attachment `README.md` includes their digests. For later releases, check [Microsoft’s latest stable WSL release](https://github.com/microsoft/WSL/releases/latest).

| Microsoft download | When to choose it |
| --- | --- |
| [x64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.x64.msi) | Intel or AMD x64 Windows. Smaller download for an x64 machine |
| [ARM64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.arm64.msi) | Manual installation on Windows on Arm. wslctl itself runs on Windows x64 |
| [x64 + ARM64 MSIXBundle](https://github.com/microsoft/WSL/releases/download/3.0.5/Microsoft.WSL_3.0.5.0_x64_ARM64.msixbundle) | Keep one file for both architectures. wslctl uses only the x64 installer in the bundle |

## First run

Use Windows 10/11 x64 (build 19041 or later) with hardware virtualization, Internet access and at least 4 GiB free for the target. Save your work before changing Windows features. Feature activation and platform updates can require an administrator and a reboot.

1. Open your chosen wizard. Choose **English** or **简体中文** from the language menu in the upper right. The wizard remembers your choice for your Windows account.
2. Select **Preflight checks** in the sidebar. Follow the wizard through Windows features, WSL runtime, distribution and Debian developer tools.
3. Check **Settings** for storage folders, proxy and download sources. Use the network button in the title bar to review or change [WSL 2 networking](docs/guide/instances.md).
4. For managed Debian, review the Linux account, package source and selected tools before confirming. Keep the program in place through any restart.
5. Choose your [accounts and SSH access](docs/guide/ssh.md). SSH defaults to port 22. Choose an available port per instance. Save the one-time credentials before acknowledging. An exported CSV contains plaintext passwords.

When installing Git, the daily account defaults to saving HTTPS credentials in **plaintext**. Clear that option to opt out. You can also [host Gitea](docs/guide/software.md) in a local Docker container. Select it explicitly to enable the server. [Docker Hub downloads](docs/guide/network.md) use the official registry by default. Choose **China mirrors** to configure DaoCloud, 1ms and Xuanyuan together for an instance.

For automation, use `wslctl-cli.exe`. It defaults to English on every invocation. Start with a read-only check and preview.

~~~powershell
.\wslctl-cli.exe doctor --json
.\wslctl-cli.exe install --distribution Debian --distro Debian-work --windows-only --dry-run
.\wslctl-cli.exe --lang zh-CN --help
~~~

[Installation and restarts](docs/guide/installation.md) · [Recovery](docs/guide/recovery.md) · [Backups and removal](docs/guide/backup.md)

## Project

wslctl starts a separate product line from WSL DevKit. Existing DevKit installations remain under their original manager. The reported Windows 11 LTSC installation success concerns that earlier build. See the [acceptance procedure](docs/development/testing.md) for wslctl.

[Contributing](AGENTS.md) · [Publishing](docs/ci/release.md) · [Changelog](CHANGELOG.md)

Developed by madnesslin. Thanks to 乐乐 for donating AI model usage credits, 龙港市产业OPC创客社区 for providing servers and office space, and everyone who tested wslctl and shared feedback.

## License

wslctl is available under the [MIT License](LICENSE.txt). Third-party components retain their own licenses.
