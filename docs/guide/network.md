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

## Connection mode

| Mode | Behavior |
| --- | --- |
| System | Uses the current Windows account's proxy settings, resolving automatic configuration per destination. Proxy environment variables are checked if Windows has no proxy |
| Direct | Hides proxy fields and ignores proxy environment variables for downloads |
| Custom proxy | Choose HTTP, HTTPS, SOCKS V4 or SOCKS V5, then enter a hostname or IP address and a port from 1 to 65535. Credentials are unsupported |

Set **WSL proxy** to **Follow host** to use the connection mode above for tasks in the instance. This hides the host and port fields. Speed tests and saved settings ignore the hidden values. Switch back to a protocol before saving to continue editing your draft. **Direct** hides the entire WSL proxy row.

To use a separate WSL proxy, select a protocol and enter both the host and port. Windows PAC rules can vary by URL. When a guest tool requires a single endpoint, enter a reachable WSL proxy. Saving validates the fields and reads back the stored settings. Use a speed test to check connectivity.

For an inherited Windows loopback proxy, wslctl uses the [active networking mode](instances.md). Mirrored can use `127.0.0.1`. Under NAT, wslctl checks the host gateway. If the mode is unknown, it keeps the original proxy address. If the proxy listens only on loopback or the address fails certificate validation, specify a reachable guest endpoint. A proxy failure never triggers a direct retry or a firewall change.

**The proxy applies only to wslctl tasks.** Configure your own terminal and SSH sessions separately. Windows and WSL automatic proxy settings may still apply. Debian APT sources and Docker registry mirrors selected during installation remain in the instance.

[APT supports HTTP, HTTPS and SOCKS V5](https://manpages.debian.org/trixie/apt/apt-transport-http.1.en.html). APT and Docker image pulls cannot use SOCKS V4. Choose a different WSL proxy for these operations.

## Check download sources

1. Choose a **Test target** under **Download sources** or **Compare mirrors**. The default is this PC. You can also choose a running distribution. Stopped instances are disabled at the bottom. Protected or unverifiable targets are unavailable.
2. Edit the settings draft and click **Speed test**. The selected target makes the requests. A guest test uses its own `curl`. It cannot start a stopped instance, install tools or switch the request to Windows. Testing leaves saved settings unchanged.
3. You can test multiple rows at once. Leaving the page cancels pending checks. Successful samples show speeds in green and failures appear in red. Bundled sources have no test button. Docker Hub tests check the manifest and sample an image layer, obtaining authorization as needed. Installation still verifies the full download.
4. **Compare mirrors** compares six online sources each for Node.js and pnpm. Review the recommendation and save your settings to apply it.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe doctor --network --json
.\wslctl-cli.exe network test --json
.\wslctl-cli.exe network test --distro Debian-work --json
~~~

The last command requires Debian-work to be running. The settings summary hides proxy addresses. Review any `unverified` results before proceeding.

## Which requests use the proxy?

wslctl applies your choice to downloads, installations, dependencies, retries, updates (including Oh My Zsh) and APT repairs. Windows trust services and programs you run independently use their own settings. Health checks for local services connect locally.

With a proxy or explicit Direct mode, online runtime updates use the official x64 MSI. Distribution setup downloads x64 files with a SHA-256 digest from the Microsoft catalog and registers them locally. Store-only distributions lacking verifiable files are excluded. See [WSL platform](platform.md).

## Choose a source

| Resource | Setting |
| --- | --- |
| Tool proxy | `network set --mode system`, `direct` or `manual` with `--address` and optional `--wsl-address`. Review and add `--yes` to save |
| Debian | `--apt-source` accepts `ustc`, `official`, `tuna`, `aliyun`, `tencent` or `huawei`. New installations initially default to USTC. Adding software keeps existing sources by default |
| fnm | `--fnm-source github` |
| Node.js | `--node-source` accepts `official`, `npmmirror`, `tencent`, `aliyun`, `tuna` or `huawei` |
| pnpm | `--pnpm-source` accepts `official`, `npmmirror`, `tencent`, `tencent-cloud`, `huawei` or `huawei-mirror` |
| Docker Hub | `--docker-source` accepts `official` (default) or `domestic` (China mirrors) |

APT checks the signed release, codename and candidate packages using isolated indexes. It saves the affected files under `/var/lib/wslctl/apt-backups/` before activating `/etc/apt/sources.list.d/wslctl.sources`. Unexpected third-party changes block replacement. Treat backups as private. A source rollback restores configuration only.

If APT has separate proxy exceptions for third-party hosts, downloads stop. Check the proxy rules in `/etc/apt/apt.conf` and `/etc/apt/apt.conf.d/` in the instance.

Select bundled fnm, Oh My Zsh, Node.js or pnpm individually in Settings in `wslctl-offline.exe`. The small GUI and CLI omit these archives. Offline APT additions also need a complete, verified dependency cache. For download failures see [recovery](recovery.md).

During initial Debian developer setup, choosing a Chinese mirror configures the corresponding Node.js or pnpm source for the daily user. The official and bundled options leave the tools’ official defaults in effect. Later, use [Accounts](ssh.md) to change mirrors separately for root or another user. Online updates to fnm itself always use GitHub.

## Docker Hub mirrors

The [Docker daemon mirror](https://docs.docker.com/docker-hub/image-library/mirror/) affects **all Docker Hub pulls in the selected Debian instance**, including Gitea. It leaves other registries, Docker Desktop and other instances alone. Docker Hub is the default source. Choose a third-party mirror only if you trust its operator.

Choose the default for new installations under **Settings → Download sources → Docker Hub**. **Official** (`official`) uses Docker Hub. Switching back removes only mirrors managed by wslctl. **China mirrors** (`domestic`) configures all three addresses together in this order.

~~~json
{
  "registry-mirrors": [
    "https://docker.m.daocloud.io",
    "https://docker.1ms.run",
    "https://docker.xuanyuan.me"
  ]
}
~~~

The speed test probes all three sites in parallel from the selected target with a shared 30-second limit. A result of `2/3 · 8.2 MiB/s` means two sites returned valid samples and the fastest reached 8.2 MiB/s. The test keeps completed samples on timeout and reports failure if none succeeded. Speed tests and recommendations leave the mirror list and its order unchanged.

An older account preference for a single mirror maps to **China mirrors**. Installed instances and pending tasks keep their recorded source. To switch an existing instance, select Docker in **Software management** or use `configure`. Older scripts can still specify a single mirror by its previous ID for an individual instance. The `network set` command maps those IDs to `domestic` and also sets the proxy mode. The example uses the system proxy.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set --mode system --docker-source domestic --yes
.\wslctl-cli.exe configure --distro Debian-work --user dev --components docker --docker-source domestic
~~~

wslctl manages only `registry-mirrors` in `/etc/docker/daemon.json`. It preserves unrelated options, backs up changes under `/var/lib/wslctl/docker-backups`, reloads Docker and checks the active addresses in order. It attempts to roll back if verification fails. When manual settings conflict, wslctl leaves them in place. Compare the file with the mirrors in `docker info` and keep the backup.

Before pulling the Gitea image, wslctl checks the Docker daemon’s HTTPS proxy. Match it to the effective WSL proxy, with only local addresses in the bypass list. If wslctl cannot verify that route, the pull stops. Review [Docker daemon proxy settings](https://docs.docker.com/engine/daemon/proxy/) or preload the exact image pinned in the project catalog. wslctl leaves daemon proxy settings unchanged.
