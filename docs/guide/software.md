# Software and developer tools

The managed Debian base prepares a daily account, `~/project`, sudo group membership, systemd and the WSL default user. The base installer locks the password until [account setup](ssh.md) assigns one. Account setup may restart the selected instance.

## Choose components

Use `list --json` to see component IDs, groups and recommendations. The wizard starts with no extras. Selection controls apply to the current tab. The CLI uses the base plan for `--profile base` and for `configure` without a component list. **Gitea requires an explicit selection** even with the base plan.

~~~powershell
.\wslctl-cli.exe list --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components zsh,eza --dry-run
.\wslctl-cli.exe install --distro Debian-work --user dev --components pnpm --dry-run
~~~

| Selection | Effect |
| --- | --- |
| Oh My Zsh | Pulls in Git and Zsh. Suggestions and highlighting require Zsh |
| Git | Prompts for commit name and email. Use `--git-identity-stdin` for one JSON line with `name` and `email` in automation |
| SSH | Installs the service. See [Accounts and SSH access](ssh.md) to set the port and manage keys |
| Docker Engine | Grants the daily account root-equivalent access via the docker group. Choose a [Docker Hub source](network.md) for the entire instance |
| Compose, Buildx or Gitea | Each selects the local Docker Engine automatically. Gitea runs in its own container |
| pnpm | Requires Node.js LTS, which in turn requires fnm |
| Full Debian upgrade | Runs last. APT simulates first and rejects removal. Existing changes are kept when a later step fails |

## Install from the offline edition

In **Settings → Download sources** in `wslctl-offline.exe`, you can choose the bundled copy of fnm, Oh My Zsh, Node.js LTS and pnpm separately. The small GUI and CLI omit these archives. APT dependencies, distribution files and container images may still need a connection. See [Network and mirrors](network.md) for sources and per-user settings.

In **Software management**, select a managed Debian instance with fnm installed and choose **Update fnm**. This checks the stable GitHub release even if you first installed the bundled copy. If `curl` is missing, the updater first installs it through APT. wslctl verifies the download size, digest and reported version before replacing the shared `/usr/local/bin/fnm`. It keeps an equal or newer installation.

## Remember Git HTTPS credentials

When you install Git, wslctl enables the equivalent of `git config --global credential.helper store` for the daily Linux account by default. It preserves existing helpers, including URL-specific settings, and leaves root's credential settings alone. Git prompts for credentials on first use. The commit name and email serve a separate purpose.

**Git stores passwords or tokens in plaintext**, usually in `~/.git-credentials`. [Git's file selection rules](https://git-scm.com/docs/git-credential-store) also allow a file under the Git configuration directory. Protect [instance backups](backup.md) accordingly. Clear **Remember HTTPS credentials** in the wizard or add `--git-credential-store off` to opt out. On an existing instance, `off` removes only the helper entry managed by wslctl. Previously stored credentials remain on disk.

~~~powershell
.\wslctl-cli.exe configure --distro Debian-work --user dev --components git --git-credential-store on
~~~

## Host a Gitea server

In software management, select **Gitea** and review both ports. The default publishes Web on `http://localhost:3000/` and Git SSH on port `2222` on loopback. The Git SSH port is separate from Debian's SSH service. Choose different, unused ports from 1 to 65535 with `--gitea-web-port` and `--gitea-ssh-port`. Access settings become read-only after deployment.

Use the first command to preview a new instance. Use the second to add a local server to an existing managed instance.

~~~powershell
.\wslctl-cli.exe install --distro Debian-git --user dev --components gitea --dry-run
.\wslctl-cli.exe configure --distro Debian-work --user dev --components gitea --gitea-access local
~~~

wslctl verifies the pinned Linux x64 image for Gitea 29.0.0, starts `wslctl-gitea` and initializes SQLite with public registration disabled. Repositories and the database persist under `/var/lib/wslctl/gitea/data`. Configuration and keys live under `/var/lib/wslctl/gitea/conf`. Keep both directories private. If the name, files or ports conflict, inspect the existing service before proceeding.

### First sign-in

1. Check that the Web address works. For LAN access, verify the certificate first.
2. From the original Windows account, choose **Show initial password** or use the following command in a private interactive terminal. The two methods share a **single retrieval**. Windows DPAPI protects the temporary password until retrieval. Avoid terminal recording and screen sharing.
3. Sign in as `wslctl-admin` and set a new password when prompted. Repeating setup will not reset that password.

~~~powershell
.\wslctl-cli.exe gitea initial-password --distro Debian-work
~~~

### Allow LAN clients

Before deploying, choose LAN access only on a trusted network. Supply a private IPv4 address or a DNS name resolving to that address. Omit the protocol and port from the host. This example previews HTTPS on port 3443 and SSH on port 2223.

~~~powershell
.\wslctl-cli.exe install --distro Debian-git --user dev --components gitea --gitea-access lan --gitea-host git.lan --gitea-web-port 3443 --gitea-ssh-port 2223 --dry-run
~~~

LAN mode publishes both ports on all guest IPv4 interfaces. Review [WSL networking](https://learn.microsoft.com/en-us/windows/wsl/networking) and restrict firewall access to trusted clients. wslctl leaves Windows network settings unchanged.

- With NAT, forward both TCP ports from the Windows LAN address to the current WSL address. Recheck forwarding after an address change.
- With mirrored networking, review Windows and Hyper-V inbound firewall rules for both ports.
- From another LAN device, check both ports and compare the self-signed HTTPS certificate's SHA-256 fingerprint with the wizard or `giteaFingerprint` in the guest check result. Stop on a mismatch. A successful Windows probe alone cannot establish reachability from another device.

## Follow APT installation

Progress shows the package or group being downloaded, unpacked or configured. If a download fails, check the named package. When APT cannot identify one archive, the prompt lists the requested group and marks the failure as unconfirmed.

- For an eligible optional package, retry, use a verified cache when offered, defer and continue, or pause. The GUI can reuse your decision to defer similar errors for this run only. It checks eligibility again for each failure. An unavailable Compose package, for example, need not prevent installation of Docker Engine.
- Deferring a component leaves its dependents pending. A deferred SSH service stays pending after account setup. Return to **Software management** to finish installation.
- Only failures before package changes qualify. Required packages, signature errors, a locked or inconsistent package database, and errors while unpacking or configuring packages stop the operation. Follow [recovery steps](recovery.md) before retrying.

The final report distinguishes recovered packages, deferred components and their blocked dependents. [Diagnostics](../reference/diagnostics.md) explains the corresponding JSON fields.

## Add missing components

Select one managed instance in software management. For a compatible older installation, confirm the helper upgrade when prompted or use `upgrade-agent --distro Debian-work --yes` after checking the target. Upgrading alone preserves existing Git and Docker settings.

Review installed, deferred and newly requested components. Verified components stay selected. You can change Git credential storage and the Docker mirror separately. Enter the Git identity again if requested. Inspect with `check --distro Debian-work --profile base --user dev --json`.

If a download fails, a verified local resource may be offered. You may retry, defer an eligible optional item or pause. Deferring fnm also defers Node.js and pnpm. In the offline edition, deferring Git requires a separate decision to use bundled Oh My Zsh with Git plugins disabled. A failed Oh My Zsh update keeps the previous version.

Exit code `4` means partial completion. Inspect `componentResults` and `deferredComponents`, then return to software management. Required packages and identity or integrity failures must be [resolved before continuing](recovery.md).
