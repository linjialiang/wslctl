# CLI reference

Run `wslctl-cli.exe [--lang en|zh-CN] <command> [options]` from a Windows terminal. Use `--help` at each level. Language selection is per invocation. `--lang` can precede or follow the command, and `--lang=zh-CN` is accepted. Omitting it selects English independently of the wizard.

~~~powershell
.\wslctl-cli.exe --help
.\wslctl-cli.exe --lang zh-CN recovery --help
.\wslctl-cli.exe doctor --lang en --json
.\wslctl-cli.exe install --distribution Debian --distro Demo --user dev --components none --dry-run --json
~~~

## Commands

| Command | Purpose and principal options |
| --- | --- |
| `doctor` | Inspect Windows, optionally `--distro` and `--install-location`. Use `--network` separately for active connectivity tests |
| `list` | List components and IDs. Use `instances` for registered distributions |
| `prepare-wsl`, `online` | [Prepare or update WSL](../guide/platform.md), then query the online list |
| `install` | Select `--windows-only` or a managed setup with `--user` and either `--profile base` or `--components`. Separate comma-delimited IDs from one another without spaces |
| `install-native` | Choose `--distribution`, `--distro` and `--root` for a native install |
| `scan-disks`, `link` | Scan `--root`, then verify `--distro` and `--path` before [linking a disk](../guide/instances.md) |
| `configure`, `check` | Add components to a managed instance or verify it. Use `check --windows-only` for identity checks. Guest checks may start the instance |
| `gitea initial-password` | Show the temporary password for `wslctl-admin` once with `--distro <name>`. Requires an interactive terminal. Redirection and `--json` are rejected |
| `upgrade-agent` | Upgrade a management helper only when a compatible wslctl record is available, with explicit `--distro` and `--yes`. Continue existing DevKit tasks in the original product |
| `update` | Update Oh My Zsh with `--component ohmyzsh --distro <name> --yes` |
| `resume` | Continue saved work under the same Windows account. The task retains its selection |
| `recovery status`, `recovery inspect-guest`, `recovery reset` | Inspect local pending state, start and inspect a pending guest, or quarantine the pending record. [Recovery guide](../guide/recovery.md) |
| `instances`, `stop`, `autostart` | List instances, stop a named distribution or set `--enable` / `--disable` for login |
| `set-default` | [Set the default instance](../guide/instances.md#set-the-default-instance) for the current Windows account with `--distro <exact-name>`. Use `--dry-run` for a preview or `--yes` for a non-interactive change |
| `backup`, `backups`, `verify-backup`, `restore`, `uninstall` | [Export, scan, validate, restore or remove](../guide/backup.md) |
| `cleanup-stale` | Preview one missing folder with `--distro <name> --dry-run`. [Cleaning up a stale registration](../guide/backup.md#clean-up-a-stale-registration) requires `--registration-id`, `--confirm-name` and `--no-backup` |
| `accounts` | [Manage accounts](../guide/ssh.md) with `list`, `create`, `shell`, `default`, `password`, `disable-password`, `delete` and `ssh` |
| `ssh-keys` | [Manage keys](../guide/ssh.md) with `--uid` or `--root` and one of `--apply`, `--rotate`, `--bind` or `--clear` |
| `network set-mode`, `network verify-mode` | [Select a WSL 2 network mode](../guide/instances.md) with `--mode` and either `--dry-run` or `--yes`. Verify the active mode with `--distro <name>` |
| `network set-nat`, `network verify-nat` | Compatibility commands. Set NAT or check specifically for NAT |
| `network show`, `network set`, `network test` | [Inspect or configure proxies and mirrors](../guide/network.md). Use `set --mode system\|direct\|manual --yes` and optional `--wsl-address` for System or Manual. Manual requires `--address`. Tests run on this PC by default. Use `--distro` to select an eligible running instance |
| `diagnostics` | Write a [diagnostic report](diagnostics.md). `--snapshot` reads only saved events and local task data |

`set-default --distro Debian-work --yes --json` returns the original and target instance names as `previousDefault` and `newDefault` under `management`. The `wouldChange` flag indicates whether the names differ. The `changed` flag indicates whether this run applied and verified a change. It is always `false` in a preview.

`instances --json` reports the issue `reason`, detected `origin` and `canCleanup` flag by registration ID in `management.issues`. Preview only eligible targets with `cleanup-stale`. Check `management.requiresExternalConsent` and `management.requiresNewDefault` to determine whether to add `--allow-external` and `--new-default`. Non-interactive writes also require `--yes`. Cleanup rejects `--all` and `--purge`.

## Git, Docker and Gitea options

Use these options with `install` or `configure`. See the [software guide](../guide/software.md) for first sign-in, HTTPS certificate verification and LAN setup.

| Option | Scope and default |
| --- | --- |
| `--git-credential-store on` or `off` | Git. Defaults to `on` for a new installation. The daily user's `store` helper writes plaintext credentials |
| `--docker-source official` or `--docker-source domestic` | Defaults to Docker Hub. `domestic` sets [three mirrors in China](../guide/network.md) for the entire instance, including Gitea. Use `network set` for the installation default or `resume` for a pending installation |
| `--gitea-access local` or `lan` | Requires `--components gitea`. Defaults to local HTTP. LAN enables HTTPS |
| `--gitea-host <host>` | Required only for LAN. Use a private IPv4 address or a DNS name resolving to one |
| `--gitea-web-port <port>`, `--gitea-ssh-port <port>` | Default to 3000 and 2222. Choose distinct ports from 1 to 65535 before installation |

For a managed instance, `check --profile base --user dev --distro Debian-work --json` reports settings under `windows`. Inspect `gitCredentialStore`, `dockerSource`, `gitea`, `giteaUrl`, `giteaFingerprint` and `giteaReachable`. The last field records whether Windows could reach both TCP ports. If it is false, check DNS, forwarding and firewall rules even if the guest passed verification.

## Automation

Use `--dry-run` where the subcommand offers it. For a confirmed non-interactive write use `--yes` and the additional target confirmations required by that operation. The switches are mutually exclusive. Pass Git identity and SSH passphrases via the supported standard input options. Do not embed credentials in arguments.

APT package progress and interactive prompts go to stderr. In an interactive terminal, use `r` to retry, `s` to defer when offered, or follow the prompt to pause. Output with `--json` stays machine-readable. Unattended runs stop when a decision is required. Exit code `4` indicates partial completion. Check [package results](diagnostics.md) before retrying.

To permit deferring Git after an eligible package failure, select Git and explicitly add `--allow-git-fallback` to `install`, `configure` or `resume`. An invalid signature or package manager fault still stops the operation.

When using `--json` parse the single JSON result, the process exit code and stable identifiers. Use [exit codes](diagnostics.md) to branch on reboot, cancellation and partial completion. Localized strings are for display. For complete elevated CLI results start a terminal as administrator under the same Windows account.
