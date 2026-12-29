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
| `upgrade-agent` | Upgrade a management helper only when a compatible wslctl record is available, with explicit `--distro` and `--yes`. Continue existing DevKit tasks in the original product |
| `update` | Update Oh My Zsh with `--component ohmyzsh --distro <name> --yes` |
| `resume` | Continue saved work under the same Windows account. The task retains its selection |
| `recovery status`, `recovery inspect-guest`, `recovery reset` | Inspect local pending state, start and inspect a pending guest, or quarantine the pending record. [Recovery guide](../guide/recovery.md) |
| `instances`, `stop`, `autostart` | List instances, stop a named distribution or set `--enable` / `--disable` for login |
| `backup`, `backups`, `verify-backup`, `restore`, `uninstall` | [Export, scan, validate, restore or remove](../guide/backup.md) |
| `ssh-keys` | [Inspect or authorize a key](../guide/ssh.md) for a verified instance and user |
| `network show`, `network set`, `network test` | [Inspect or configure proxies and mirrors](../guide/network.md) |
| `diagnostics` | Write a [diagnostic report](diagnostics.md). `--snapshot` reads only saved events and local task data |

## Automation

Use `--dry-run` where the subcommand offers it. For a confirmed non-interactive write use `--yes` and the additional target confirmations required by that operation. The switches are mutually exclusive. Pass Git identity and SSH passphrases via the supported standard input options. Do not embed credentials in arguments.

To permit deferring Git after an eligible package failure, select Git and explicitly add `--allow-git-fallback` to `install`, `configure` or `resume`. An invalid signature or package manager fault still stops the operation.

When using `--json` parse the single JSON result, the process exit code and stable identifiers. Use [exit codes](diagnostics.md) to branch on reboot, cancellation and partial completion. Localized strings are for display. For complete elevated CLI results start a terminal as administrator under the same Windows account.
