# Backup, restore and removal

Set the backup folder in **Settings**. Changing it leaves existing archives in place. To restore from another folder, select it in Settings first.

## Export one instance

1. Open **Backup and restore → Back up**. Use **Refresh** to query WSL. You can also start a backup from **My instances → Manage**.
2. Under **Existing instance**, select one instance. Check its name, location, ownership, running state and default status. The backup name is generated automatically.
3. Save work, stop application writes and take application-specific database backups. Close terminals and IDE sessions. Confirm termination if the instance is running. The instance stays stopped after export. Mounted Windows drives, other volumes and host configuration need separate backups.

New backups record the instance name, registration ID, WSL version, original path, ownership, previous running and default states, time, size and digest in `metadata.json`. Sign-in startup, Linux distribution, release and architecture are recorded when available. Use the original host state for reference.

Choose a restricted folder on a fixed disk outside the instance directories, preferably encrypted and on another drive. Ensure there is room for every export. The TAR is unencrypted and may contain secrets. Keep it out of repositories and issue reports.

If you use [Git or Gitea](software.md), assume the archive contains plaintext Git credentials, private repositories, the Gitea database and server keys. The Windows account's one-time password retrieval is separate from the export. Complete the administrator's first sign-in before relying on a restored copy.

~~~powershell
.\wslctl-cli.exe backup --distro Debian-work --output E:\WSL-Backups --dry-run
~~~

Review the list before replacing `--dry-run` with `--yes`. Check each result. Keep each completed `backup-…` directory intact with `filesystem.tar`, `metadata.json` and `SHA256SUMS`. Keep a trusted copy of the checksums separately. Ignore interrupted `.partial-` directories.

## Verify and restore

Switch to **Restore** and **Refresh** the configured backup folder. Choose a **Saved instance** and review the metadata. The original name is prefilled. Rename it if it conflicts with an existing instance. The destination combines your installation root and instance name. You can also browse for a different parent folder. Check the final path again after renaming.

Use a real backup path from the scan. Scanning checks metadata and size. Full verification checks the archive hash and TAR structure. Restore only a backup with a trusted origin, including compatible DevKit backups.

~~~powershell
.\wslctl-cli.exe backups --root E:\WSL-Backups
.\wslctl-cli.exe verify-backup --source E:\WSL-Backups\backup-123-Example
.\wslctl-cli.exe restore --source E:\WSL-Backups\backup-123-Example --distro Debian-copy --install-location D:\WSL\Debian-copy --dry-run
~~~

Use an available name and a new directory. After review, replace `--dry-run` with `--yes`. The copy has an independent registration and keeps the source WSL version. Before first launch isolate the network, then check default user, keys, services, ports and application data. A failed restore may leave a partial registration. Inspect it before retrying.

## Remove an instance

**Unregistering permanently deletes the selected distribution's data.** Verify an independent backup first. In **Uninstall**, refresh the count and select one existing instance at a time. Review the details and backup options, then type the requested confirmation. The wizard defaults to backing up in the folder from Settings. When the list is empty, the selector is disabled and Refresh remains available. The following command previews one removal.

~~~powershell
.\wslctl-cli.exe uninstall --distro Debian-work --backup-dir E:\WSL-Backups --new-default Ubuntu-lab --dry-run
~~~

`--new-default` is needed when removing the default while another regular instance remains. Check `--confirm-name` for every target and `--allow-external` for external instances. A backup directory or explicit `--no-backup` is required. Entries with uncertain identity require investigation.

## Clean up a stale registration

WSL can retain a registration after someone deletes its installation folder. **Unregistering permanently deletes associated data. A missing folder cannot be backed up.** Stop if the folder may have moved, the drive letter changed or you need to recover data. Check that the original disk is online and readable, then verify the account, instance name and original path.

In **Uninstall**, choose **Review cleanup…** on that row. Type the exact name and acknowledge removal without a backup. Cleanup requires a stopped instance, a confirmed missing folder and verified ownership. Offline drives, access errors, registration conflicts, application instances and linked disks block cleanup. If only the virtual disk file is missing, investigate first. Keep the directory and registry entries intact.

In the CLI, inspect the list and preview one target.

~~~powershell
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe cleanup-stale --distro Debian-work --dry-run --json
~~~

Check `management.target` in the preview. Only after accepting the data loss, replace the example GUID below with the full `management.target.id`, keeping the braces and quotes. Add `--allow-external` for an external instance. If `requiresNewDefault` is `true`, supply `--new-default` with a regular instance to keep. When multiple registrations are stale, clear the default last.

~~~powershell
.\wslctl-cli.exe cleanup-stale --distro Debian-work --registration-id '{GUID}' --confirm-name Debian-work --no-backup
~~~

After verifying removal, wslctl clears its own sign-in entry and archives the matching managed or restored receipt. If interrupted or unsuccessful, refresh the list and verify the default and outcome before attempting further operations. To remove WSL, start and confirm a separate purge after cleanup.

## Remove WSL

The wizard enables **Remove WSL** only after a refresh confirms that the current account has no registered instances. Manage app-owned distributions such as Docker Desktop through their owning application. Resolve linked disks or uncertain ownership first and keep the original disk safe.

Close affected applications and have other users save their work. After administrator confirmation, removal uninstalls the runtime and disables Windows Subsystem for Linux and Virtual Machine Platform for **all users**. Windows may need to restart. The CLI also requires `--confirm-platform`. If interrupted, refresh the instance list and review the report.
