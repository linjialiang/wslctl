# Download and installation

## Check the host

Use Windows 10 or 11 x64, build 19041 or later, with hardware virtualization. Allow at least 4 GiB free on the system drive and at the target. Leave additional room for downloads, software and backups. All three programs contain the Linux helper. Running them requires neither a language runtime nor an AI service.

## Choose and verify release assets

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

## Start the program

Double-click your chosen GUI or run the CLI from a terminal. In the offline GUI, open **About** to export licenses and fnm source. See [Microsoft installer downloads](platform.md) for the WSL runtime.

Start with [host diagnostics](index.md). Review [platform changes](platform.md) before authorizing them. To move the programs later, finish pending tasks and disable per-instance sign-in startup first, then enable it again at the new location.
