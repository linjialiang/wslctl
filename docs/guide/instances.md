# Manage instances

## Check WSL 2 networking

Use the network badge in the title bar to check the configured mode and the mode reported by WSL. Opening the wizard leaves stopped distributions alone. **Start and verify** explicitly starts the named distribution. After explicit verification, a stopped distribution can reuse the result until Windows restarts. A running distribution is checked again before changes. New systems can prepare WSL before the first guest check.

When a different mode is detected, you can inspect instances, export diagnostics, change app preferences and back up data. Save open work first. **Switch to NAT** backs up an existing `%USERPROFILE%\.wslconfig` alongside it and sets `networkingMode=nat`. This affects all your WSL 2 distributions. Restart WSL or Windows manually and check again. A policy, unsupported WSL version or fallback to VirtioProxy can prevent NAT from taking effect.

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set-nat --dry-run
.\wslctl-cli.exe network set-nat --yes
# After restarting WSL or Windows
.\wslctl-cli.exe network verify-nat --distro Debian-work
~~~

## Inspect an instance

Use **My instances** to start or stop an instance. Open **Manage** to inspect details, manage accounts, toggle sign-in startup and back up an instance. A name can be reused by Windows after removal. wslctl also checks the registration ID, version, account and location before changing an instance.

| Status | Available workflow |
| --- | --- |
| Managed | Review the installation record, check the guest and add software |
| External | Manage as a separate distribution, with extra confirmation for removal |
| Restored | Keep the new registration separate from its source |
| Linked | Back up the original disk. Individual removal is blocked, bulk removal skips it and platform purge is blocked |
| Protected or unknown | Investigate ownership before attempting changes |

WSL DevKit has a separate state directory. Continue its pending tasks and manage its keys with that program. Ordinary DevKit distributions appear as external. Preserve DevKit's original disk protection records so wslctl can recognize previously linked disks. If identity or protection is uncertain, stop and verify the original disk.

## Set the default instance

Running `wsl` opens the default instance for the current Windows account. In **My instances**, a green **Default** badge marks the current choice. Open **Manage** and select **Set as default** on the target row and wait for the list to refresh.

You can select a verified managed, external, restored or linked instance whether it is running or stopped. Changing the default leaves all instances in their current state and preserves sign-in settings. App-internal and unverified instances are ineligible.

In the CLI, copy the exact name from the instance list. The following example previews the change to `Debian-work` and applies it after you check the target. Verify that the asterisk in `wsl -l -v` appears next to the selected instance.

~~~powershell
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe set-default --distro Debian-work --dry-run
.\wslctl-cli.exe set-default --distro Debian-work --yes
wsl -l -v
~~~

Selecting the current default again leaves it unchanged. If the change fails or the result is uncertain, refresh the list and check the default with `wsl -l -v`.

## Stop or start at sign-in

~~~powershell
.\wslctl-cli.exe stop --distro Debian-work --dry-run
.\wslctl-cli.exe autostart --distro Debian-work --enable --dry-run
.\wslctl-cli.exe autostart --distro Debian-work --disable --dry-run
~~~

Save all work before replacing `--dry-run` with `--yes`. Stopping terminates the selected instance's processes. Sign-in startup checks identity and uses `/bin/sleep infinity` to keep a compatible distribution alive after login. Finish first-run setup first. Disabling startup affects future sessions. Windows policy may delay it. Separate system services still need their own configuration.

## Reconnect a disk after reinstalling Windows

1. Back up the disk separately, retain encryption keys and verify access to the drive. Make sure another account or VM has not mounted it.
2. Scan its parent folder. The scan checks the folder itself and its immediate subfolders for `ext4.vhdx`. Select one trusted, offline WSL 2 ext4 disk and choose an unused name.
3. Check the full path and registration name in the preview. In-place registration uses the original file. Protect it from external `wsl --unregister` commands, which can delete it.

~~~powershell
.\wslctl-cli.exe scan-disks --root D:\WSL --json
.\wslctl-cli.exe link --distro Debian-linked --path D:\WSL\Debian-work\ext4.vhdx --dry-run
~~~

After approval, verify registration with `wsl -l -v`. Check the default user, services, keys and mounts before resuming work. If the result is uncertain, keep the disk and inspect the registration before any retry. For an exported TAR, use [restore](backup.md).
