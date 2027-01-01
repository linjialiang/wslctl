# Manage instances

## Check WSL 2 networking

Click the network button in the title bar to compare the configured, active and recommended modes. Opening the wizard preserves your settings and leaves stopped distributions alone. **Start and verify** starts the named distribution to check the active mode.

| Choice | Effect |
| --- | --- |
| Automatic (`auto`) | Prefers Mirrored on both Windows 10 and Windows 11. WSL determines the active mode |
| Mirrored (`mirrored`) | Mirrors Windows network interfaces in WSL |
| NAT (`nat`) | Uses WSL's default address translation |
| VirtioProxy / Consomme (`virtioproxy` or `consomme`) | Two names for the same [WSL networking mode](https://learn.microsoft.com/en-us/windows/wsl/wsl-config) |
| None (`none`) | Disconnects WSL from the network. Steps requiring connectivity may fail |
| Bridged (`bridged`) | Uses the configured virtual switch. WSL has deprecated this option |

**The change affects every WSL 2 distribution under your Windows account.** Save your work, select a mode and apply it. wslctl backs up an existing `%USERPROFILE%\.wslconfig` in the same folder and updates `networkingMode`. Restart WSL or Windows manually, then check the active mode again.

Installation, updates, backup and removal remain available under all modes, even during detection, when all instances have stopped or when the active mode is unknown. If WSL falls back, the toolbar shows the active mode and the dialog keeps the configured preference. A new setting can remain pending until the virtual machine restarts. For connection failures, check [network and proxy settings](network.md).

~~~powershell
.\wslctl-cli.exe network show --json
.\wslctl-cli.exe network set-mode --mode auto --dry-run
.\wslctl-cli.exe network set-mode --mode auto --yes
# After restarting WSL or Windows
.\wslctl-cli.exe network verify-mode --distro Debian-work
~~~

Replace `auto` with a mode from the table to select it directly. The original `network set-nat` and `network verify-nat` commands remain available for NAT-specific workflows.

## Inspect an instance

In **My instances**, review the total number of instances and the running and stopped counts. Select **Refresh** to update the list, then choose **Manage** on the relevant row to start or stop the instance, inspect its details, manage [accounts](ssh.md), change sign-in startup or [back it up](backup.md). Windows can reuse a name after removal. wslctl verifies the registration ID, version, account and location before applying changes.

**Restart instances** appears to the left of **Refresh**. Save your work and review the list before confirming. Each listed instance stops and starts in turn, interrupting its processes and sessions. Stopped, linked, protected and unidentified instances are skipped. If no eligible instance is running, the button is disabled. Review the individual results if a step fails.

The default distribution and sign-in startup settings are preserved. This action leaves the WSL 2 virtual machine in place, so changes to `.wslconfig` may still be pending.

| Status | Available workflow |
| --- | --- |
| Managed | Review the installation record, check the guest and add software |
| External | Manage as a separate distribution, with extra confirmation for removal |
| Restored | Keep the new registration separate from its source |
| Linked | Back up the original disk. Its registration blocks instance removal and WSL removal |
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
