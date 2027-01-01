# Accounts and SSH access

## Manage local users

Managed Debian setup can create a daily user. On other distributions, complete initialization first, then use **Accounts** to create users, set passwords and keys, and configure SSH as needed. These distributions skip automatic Debian developer setup.

Open **My instances → Manage → Accounts**. Inspecting a stopped instance asks for permission to start it. The list includes root and verified local users with UIDs of 1000 or higher, excluding reserved accounts. Users with interactive login disabled are included. Refresh after creating an account in a terminal to see the actual UID, login shell and password status.

- Choose **Add user**, enter an unused username and select an available shell. The new account starts with password login disabled and receives no automatic sudo or Docker privileges.
- Choose **Edit** to reset a password, generate a random one, enter your own or manage keys. **Disable password** disables password authentication and keeps authorized keys. Existing passwords cannot be retrieved.
- Choose another login shell for a daily user. Both `false` and `nologin` block interactive sign-in. Adding Zsh later preserves an explicit shell choice.
- **Set as default** changes the instance’s default login. Restart that instance if needed. Review changes to the managed primary account and privileges first. See [Instances](instances.md) to choose which distribution Windows opens by default.
- Before deleting a user, switch the default user, stop the user’s processes and confirm the exact username. The home folder remains. Root cannot be deleted.

~~~powershell
.\wslctl-cli.exe accounts list --distro Debian-work --json
.\wslctl-cli.exe accounts create --distro Debian-work --user alice --shell /bin/bash --yes
~~~

List users again to confirm the UID. The following commands assume UID 1001 and an available Zsh shell.

~~~powershell
.\wslctl-cli.exe accounts shell --distro Debian-work --uid 1001 --shell /bin/zsh --yes
.\wslctl-cli.exe accounts default --distro Debian-work --uid 1001 --yes
~~~

Use the wizard to set a password, or supply one line through a secure pipe to `accounts password` with `--distro`, `--uid`, `--password-stdin` and `--yes`. Keep credentials out of command arguments. Use `accounts disable-password` to disable passwords. For `accounts delete`, also supply `--confirm-user` and the exact username.

## Set mirrors for one Debian user

Open **Accounts → Edit → User mirrors** for root or the chosen daily user. Select the Node.js distribution source and pnpm registry separately. Open a new shell to use the settings. wslctl checks the UID, login name and home directory, then loads `FNM_NODE_DIST_MIRROR` and `pnpm_config_registry` for that user. Choosing the official source removes only the corresponding override managed by wslctl. Other accounts, npm, `.npmrc` and proxy settings stay unchanged.

## Connect using a shortcut

The managed Debian installation wizard selects **Enable SSH shortcuts** by default. You can also choose **Set up SSH** in Accounts. The default port is `22`. Each instance needs its own port, shared by all its users. If port 22 is taken, choose a free one such as `2201`. Avoid ports used by Windows services and Gitea.

Automatic setup requires an initialized WSL 2 instance running `systemd` as PID 1. Check with `cat /proc/1/comm` in the instance. Support depends on the installed packages and service configuration.

- On Debian, Ubuntu and other systems with `apt-get`, setup installs `openssh-server` and `iproute2` if needed. Manual SSH setup uses the existing repositories and reports the package or group if installation fails. Resolve the failure before retrying.
- On Fedora and other systems with `dnf`, setup installs `openssh-server` and `iproute` if needed.
- On other distributions, install `sshd` and `ss` first. The system must provide `ssh.service` or `sshd.service`, and OpenSSH must read `/etc/ssh/sshd_config.d/00-wslctl.conf`.

Confirm to enable and restart the service. Setup checks the effective configuration and verifies that the service listens on the selected port alone. Root uses key-only SSH authentication. The tool does not add firewall exceptions. To connect to a running instance, use a Windows terminal.

~~~powershell
ssh debian-work-dev
ssh debian-work-root
~~~

Aliases use lowercase `instance-username` names. Check the actual port, host verification and key authorization separately. Binding a key alone does not start the SSH service. If Windows cannot verify the running service, check the Windows OpenSSH client, WSL localhost forwarding and firewall rules. Investigate any host identity change before connecting. Keep host key checking enabled.

## Authorize and rotate keys

- **Create & authorize** generates an Ed25519 key. Select passphrase protection to encrypt the private key. Without a passphrase the key is stored unencrypted.
- Reuse a managed key or authorize an existing `.pub` file. Keep the external private key yourself and make it available to the Windows SSH client, for example through an agent.
- **Rotate key** replaces the managed key and updates authorization and the alias. **Clear key** removes the managed authorization and alias, retaining local key files by default. Select permanent removal only if you no longer need the managed pair. External files and manual configuration remain.
- A managed private key for UID 1000 lives at `%USERPROFILE%\.ssh\key\wslctl\<GUID>\uid-1000\id_ed25519`. The adjacent `.pub` file is public. Protect the private key, binding record, Windows profile and backups. If ownership conflicts arise, preserve the files and check Windows permissions, the Linux account, `.ssh` (0700) and `authorized_keys` (0600).

~~~powershell
.\wslctl-cli.exe accounts ssh --distro Debian-work --port 22 --yes
.\wslctl-cli.exe ssh-keys --distro Debian-work --uid 1000 --json
.\wslctl-cli.exe ssh-keys --distro Debian-work --uid 1000 --apply --yes
~~~

For a new key, add `--passphrase-stdin` to supply a non-empty passphrase through a secure pipe. Use `--rotate` for rotation, `--bind C:\keys\alice.pub` for an existing public key and `--clear` for revocation. Each write requires `--yes`. Use `--root` or UID 0 only when explicitly managing the root account.

## Recover an interrupted operation

Open **Accounts → Refresh** and find the affected UID. You can also inspect the status with `accounts list --distro Debian-work --json`.

- **Pending** (`pendingKey` is `true`) means a key operation is unfinished, even if the guest already has the public key. Choose **Edit → Retry key setup**, verify the UID, fingerprint and path, then confirm. This reuses the same key and passphrase. The CLI values `authorize`, `rotate` and `bind` in `pendingAction` correspond to `--apply`, `--rotate` and `--bind original-public-key-path`. An external public key must have the same path and contents as before.
- Choose **Clear key** to cancel a pending operation, even if an external public key never reached the guest. This removes the authorizations and alias managed by the tool for this account. External files remain intact. Bind a different key afterwards if needed.
- **Review** (`keyIssue` is present) pauses changes to the affected UID. For `accounts.config`, back up the Windows user's `.ssh/config` and check for duplicate Host entries and stale instance blocks. For other identity issues, verify the username, UID, home directory, ownership and permissions of the managed key folder. Keep the original files and refresh after resolving the issue. Other verified users remain available.
- If user creation was interrupted and the installer cannot verify the new account's identity, it skips password setup and key authorization. Save any other credentials, acknowledge the notice, verify the UID and home directory, then set the password and keys manually. The optional local root password is generated only when locked or empty. Reset it manually if a password exists or its status is unknown.
