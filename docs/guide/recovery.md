# Repair & resume

Choose **Repair & resume** for a saved or failed installation. Use **Preflight checks** to investigate platform requirements and **Export diagnostics** to collect a report before making changes.

## Preserve the task first

Use the original Windows account, version and instance. Keep the executable in place. Before retrying, save a snapshot and check what is pending.

~~~powershell
.\wslctl-cli.exe recovery status --json
.\wslctl-cli.exe diagnostics --snapshot --json
.\wslctl-cli.exe instances --json
~~~

If registration is uncertain, compare the instance list, directory and report. Avoid starting another install with the same name. An existing installation from WSL DevKit must be continued with its original program.

| Symptom | Next step |
| --- | --- |
| Platform asks for an update | Follow [platform recovery](platform.md). Wait for the version check before retrying the list |
| Download interrupted | Check [both networks](network.md). Retry, choose a verified local fallback when offered, defer an optional component or pause |
| Unknown account or directory | Check SID, registration and original location. Preserve conflicting accounts and files |
| `state.locked` or `state.changed` | Wait for the other operation to finish and refresh the status |
| `state.version` or `state.corrupted` | Keep the original files and report. Verify the matching program version before considering a reset |

## Inspect Debian

For a registered pending instance, `recovery inspect-guest --distro Debian-work --json` starts it to inspect the account, locks, free bytes and inodes, APT sources, package audit and dependencies. Check the target before running it.

If the last task finished partially, check `packageResults` for the failed package, requested group and cause. Retry pending components in [Software management](software.md). Automatic deferral applies only to one run. Resume a task that requires bundled resources with the original offline wizard.

For `base.apt.interrupted` or `ca-certificates` failures, inspect `guestHealth.caPackageState`, `auditClean` and `aptResult`. A certificate file can exist during an unfinished package transaction. Wait for locks, free space safely and review the simulation. Only authorize an offered repair after backing up. Never remove locks or bypass signature checks. Verify that the package is `installed`, the audit is clean and dependencies pass, then resume the pending task with `resume --yes`.

If account setup conflicts before binding, use the offered rename or skip option. Skipping retains the distribution. A separately interrupted `configure` operation should be rerun with its original account and options.

## Abandon a pending task

Preview `recovery reset --dry-run` first. After explicit approval, `recovery reset --yes` quarantines only the pending record. It keeps the distribution, backups and completed records. [Removing a distribution](backup.md) requires a separate decision.
