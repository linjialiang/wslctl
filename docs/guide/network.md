# Network and mirrors

## Save your settings

Open **Settings** in the sidebar to edit storage locations, connection mode and download sources. **Reset** and **Apply & return** change the draft. Select **Save settings** to apply it to the current Windows account. Cancel or switch to another page to discard unsaved changes.

If a download fails during setup, open Settings from the error prompt. Saving or canceling returns you to the prompt. Choose whether to retry or pause. Saving new paths leaves existing instances, backups and pending tasks in place.

## Choose storage folders

Click **Browse** next to a folder and select a directory on a fixed local drive. Paste a path into the Windows address bar to jump to it. Cancel preserves your draft. The two folders must be separate and neither may contain the other. Avoid drive roots, directory links and the state directories for wslctl and the former WSL DevKit.

| Setting | Default location | Example |
| --- | --- | --- |
| Install root | `%LOCALAPPDATA%\wslctl\instances` | If `D:\WSL\Debian` is registered, choose `D:\WSL` for new instances. Avoid the registered directory itself and its subdirectories |
| Backup folder | `%LOCALAPPDATA%\wslctl\backups` | Choose `E:\WSL-Backups`. Avoid registered instance folders, their parents and their subdirectories |

wslctl checks the paths again when you save. If the proxy or source settings fail to save, it attempts to restore your previous folder settings. To restore the default folders and network settings, click **Reset**, review the draft and save it.

## Test the connection

1. Choose a mode and click **Test** next to it. A green check means Windows could retrieve the Microsoft distribution catalog. A red cross indicates a connection or validation failure.
2. Enter a registered WSL 2 instance name and click **Run test** on the **WSL test** row. This starts that instance, checks its network mode and tests the connection using the instance’s `curl`.
3. If the two results differ, check the proxy listener and firewall. You can specify a separate proxy for WSL while keeping Windows settings intact.

| Mode | Behavior |
| --- | --- |
| System | Displays the current Windows user’s static proxy. Resolves PAC and automatic discovery for each target URL. If Windows has no proxy, checks `HTTPS_PROXY`, `ALL_PROXY` and `HTTP_PROXY` in order. ENV marks an environment setting |
| Direct | Hides both addresses and ignores previous proxy values and inherited proxy variables |
| Manual HTTP | Enter `http://host:port`. Only unauthenticated HTTP proxies are supported. Leave credentials out of the address |

In [WSL NAT mode](instances.md), Linux loopback refers to the instance itself. When the WSL field is blank, wslctl maps a Windows loopback proxy to the verified host gateway and keeps the port. A service bound only to Windows loopback may be unreachable there. Supply a separate WSL address if your system uses a per-URL proxy script. wslctl leaves firewall rules alone and stops on proxy failure.

Changing network mode preserves the proxy settings. If the gateway check fails in [Mirrored mode](https://learn.microsoft.com/en-us/windows/wsl/networking#mirrored-mode-networking), try entering the Windows proxy's IPv4 loopback address and actual port in **WSL proxy**, for example `http://127.0.0.1:1080`. Run the WSL test again. None disables WSL networking.

## Check download sources

Click **Speed test** beside a source to download a bounded sample from Windows. A green rate measures that transfer. A red cross means wslctl could not obtain a valid sample. Bundled fnm requires no download. The Docker Hub test uses a pinned image manifest and layer. An authentication challenge cannot count as a successful transfer. Installation still performs full integrity checks.

Choose **Compare mirrors** to compare Node.js and pnpm mirrors and check fnm availability. Run the preflight in Windows or specify a managed Debian instance for a guest test. Check version, archive and digest results before applying the recommendation.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

The last command starts a managed instance. The settings summary hides proxy addresses. Review any `unverified` results before proceeding.

## Which requests use the proxy?

wslctl applies your choice to downloads, installations, dependencies, retries, updates and APT repairs. Windows trust services and programs you run independently use their own settings. Health checks for local services connect locally.

With a proxy or explicit Direct mode, runtime updates use the official x64 MSI. Distribution setup downloads x64 files with a SHA-256 digest from the Microsoft catalog and registers them locally. Store-only distributions lacking verifiable files are excluded. See [WSL platform](platform.md).

## Choose a source

| Resource | Setting |
| --- | --- |
| Tool proxy | `network set --mode system`, `direct` or `manual` with `--address` and optional `--wsl-address`. Review and add `--yes` to save |
| Debian | `--apt-source ustc` or `official`. New environments use the default in Settings, initially USTC. Adding software keeps existing sources by default |
| fnm | `--fnm-source github` or `builtin` |
| Node.js and pnpm | `--node-source` and `--pnpm-source` independently support `official`, `npmmirror` or `tencent` |
| Docker Hub | `--docker-source official` (default), `daocloud` or `1ms` |

APT checks the signed release, codename and candidate packages using isolated indexes. It saves the affected files under `/var/lib/wslctl/apt-backups/` before activating `/etc/apt/sources.list.d/wslctl.sources`. Unexpected third-party changes block replacement. Treat backups as private. A source rollback restores configuration only.

If APT has separate proxy exceptions for third-party hosts, downloads stop. Check the proxy rules in `/etc/apt/apt.conf` and `/etc/apt/apt.conf.d/` in the instance.

fnm and Oh My Zsh include fallback resources. A stalled fnm download can switch to the bundled copy when offered. Offline Node.js, pnpm and APT additions require complete, verified archives. A recorded baseline alone cannot supply the files. For download failures see [recovery](recovery.md).

## Docker Hub mirrors

The [Docker daemon mirror](https://docs.docker.com/docker-hub/image-library/mirror/) affects **all Docker Hub pulls in the selected Debian instance**, including Gitea. It leaves other registries, Docker Desktop and other instances alone. Docker Hub is the default source. Choose a third-party mirror only if you trust its operator.

| Choice | Endpoint |
| --- | --- |
| `official` | Docker Hub, no managed mirror |
| `daocloud` | `https://docker.m.daocloud.io` |
| `1ms` | `https://docker.1ms.run` |

Set your default for new Docker installations in **Settings** or with `network set`. Review your current proxy settings first because this command also sets the proxy mode. The example selects the system proxy. For one instance, select Docker and use `install` or `configure` with `--docker-source`. To return to Docker Hub, select `official`.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source daocloud --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source 1ms
~~~

wslctl manages only `registry-mirrors` in `/etc/docker/daemon.json`. It preserves unrelated options, backs up changes under `/var/lib/wslctl/docker-backups`, reloads Docker and checks the active mirror. If an existing mirror conflicts, review the daemon configuration and current service settings. Avoid deleting the configuration or backup to bypass a conflict.

Before pulling the Gitea image, wslctl checks the Docker daemon’s HTTPS proxy. Match it to the effective WSL proxy, with only local addresses in the bypass list. If wslctl cannot verify that route, the pull stops. Review [Docker daemon proxy settings](https://docs.docker.com/engine/daemon/proxy/) or preload the exact image pinned in the project catalog. wslctl leaves daemon proxy settings unchanged.
