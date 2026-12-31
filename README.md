# wslctl

[简体中文](README-CN.md) · [User guide](docs/guide/index.md) · [CLI reference](docs/reference/cli.md) · [Build from source](docs/development/index.md)

Manage Windows Subsystem for Linux from a Windows x64 wizard or the command line. Install WSL, create a managed Debian development environment, register another distribution, or reconnect a backed-up WSL 2 disk. Manage each instance's software, startup, users, SSH access and backups separately.

## Download and verify

Open **Releases** in the wslctl repository on GitHub, Gitee or CNB. For a release candidate, look for the prerelease tag. Download `wslctl-<version>-windows-x64.zip` and `SHA256SUMS` from the same release. The ZIP includes both programs, which must stay together for the CLI to configure sign-in startup. The local Gitea repository stores source only.

Run these commands from the download folder. Compare the first hash with the ZIP entry before extraction, then run the other two from the extracted folder and compare both executable hashes. Stop on a mismatch. Check the signing status in the release notes.

~~~powershell
$archive = Read-Host "ZIP"
certutil -hashfile "$archive" SHA256
certutil -hashfile wslctl.exe SHA256
certutil -hashfile wslctl-cli.exe SHA256
~~~

## First run

Use Windows 10/11 x64 (build 19041 or later) with hardware virtualization, Internet access and at least 4 GiB free for the target. Save your work before changing Windows features. Feature activation and platform updates can require an administrator and a reboot.

1. Open `wslctl.exe`. Choose **English** or **简体中文** from the language menu in the upper right. The wizard remembers your choice for your Windows account.
2. Select **Preflight checks** in the sidebar. Prepare the WSL platform if required, then select a distribution, an unused name and a local folder.
3. Check **Settings** for storage folders, proxy and download sources. Use the network button in the title bar to review or change [WSL 2 networking](docs/guide/instances.md).
4. For managed Debian, review the Linux account, package source and selected tools before confirming. Keep the program in place through any restart.
5. Choose your [accounts and SSH access](docs/guide/ssh.md). SSH defaults to port 22. Choose an available port per instance. Save the one-time credentials before acknowledging. An exported CSV contains plaintext passwords.

When installing Git, the daily account defaults to saving HTTPS credentials in **plaintext**. Clear that option to opt out. You can also [host Gitea](docs/guide/software.md) in a local Docker container. Select it explicitly to enable the server. [Docker Hub downloads](docs/guide/network.md) use the official source by default, with DaoCloud and 1ms available per instance.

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
