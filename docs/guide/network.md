# Network and mirrors

## Configure downloads in the wizard

1. Select **Proxy settings** in the sidebar. In the right pane, choose the connection mode and download sources.
2. To compare mirrors, test from Windows or enter a managed Debian instance name to start it and test from Linux. Applying a recommendation or resetting the form changes only the draft.
3. Save to apply the settings and return to the previous page. Cancel or switch to another sidebar page to discard unsaved changes.

If a software download fails, you can open the same settings from the error prompt. Saving or canceling returns you to that prompt. Choose whether to retry or pause the installation.

## Distinguish host and guest traffic

Network settings belong to the current Windows account and apply to wslctl. System mode checks `HTTPS_PROXY`, `ALL_PROXY`, `HTTP_PROXY` and the Windows static proxy in order. Direct mode skips proxies. Manual mode accepts an unauthenticated `http://host:port` address. Leave credentials out of all URLs. A separate WSL address can be set if the Windows proxy is unreachable from the guest. Under NAT, guest loopback typically refers to Linux itself.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

The last command starts a managed instance. A Windows probe alone cannot verify Linux connectivity. Review each status, including `unverified`, and confirm that version metadata, archives and digests are all available before choosing by speed. Apply the recommendation explicitly. Native WSL commands, Microsoft Store and APT use their own network settings.

## Choose a source

| Resource | Setting |
| --- | --- |
| Tool proxy | `network set --mode system`, `direct` or `manual` with `--address` and optional `--wsl-address`. Review and add `--yes` to save |
| Debian | `--apt-source ustc` or `official`. New environments default to USTC. Adding software keeps existing sources by default |
| fnm | `--fnm-source github` or `builtin` |
| Node.js and pnpm | `--node-source` and `--pnpm-source` independently support `official`, `npmmirror` or `tencent` |
| Docker Hub | `--docker-source official` (default), `daocloud` or `1ms` |

APT checks the signed release, codename and candidate packages using isolated indexes. It saves the affected files under `/var/lib/wslctl/apt-backups/` before activating `/etc/apt/sources.list.d/wslctl.sources`. Unexpected third-party changes block replacement. Treat backups as private. A source rollback restores configuration only.

fnm and Oh My Zsh include fallback resources. A stalled fnm download can switch to the bundled copy when offered. Offline Node.js, pnpm and APT additions require complete, verified archives. A recorded baseline alone cannot supply the files. For download failures see [recovery](recovery.md).

## Docker Hub mirrors

The [Docker daemon mirror](https://docs.docker.com/docker-hub/image-library/mirror/) affects **all Docker Hub pulls in the selected Debian instance**, including Gitea. It leaves other registries, Docker Desktop and other instances alone. The official setting uses Docker Hub directly. Choose a third-party mirror only if you trust its operator.

| Choice | Endpoint |
| --- | --- |
| `official` | Docker Hub, no managed mirror |
| `daocloud` | `https://docker.m.daocloud.io` |
| `1ms` | `https://docker.1ms.run` |

Set your default for new Docker installations in **Proxy settings** or with `network set`. Review your current proxy settings first because this command also sets the proxy mode. The example selects the system proxy. For one instance, select Docker and use `install` or `configure` with `--docker-source`. To return to Docker Hub, select `official`.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source daocloud --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source 1ms
~~~

wslctl manages only `registry-mirrors` in `/etc/docker/daemon.json`. It preserves unrelated options, backs up changes under `/var/lib/wslctl/docker-backups`, reloads Docker and checks the active mirror. If an existing mirror conflicts, review the daemon configuration and current service settings. Avoid deleting the configuration or backup to bypass a conflict.
