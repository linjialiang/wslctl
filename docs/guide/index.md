# Getting started

Resize or maximize the window to expand the workspace. Press **F11** to toggle full screen. **Esc** first dismisses the active menu or cancelable dialog. Press it again to leave full screen.

## Find a task

- Use **Preflight checks** to review virtualization, disk space and WSL prerequisites. Check the [WSL 2 network mode](instances.md) in the title bar before making changes.
- **Install** shows four steps for Windows features, the WSL runtime, distribution installation and developer tools. The progress bar distinguishes completed, active and upcoming steps. On other distributions, complete initialization and set up users and SSH in [Accounts](ssh.md).
- **Backup and restore** has separate tabs for one instance or one saved backup. **Uninstall** removes one instance at a time. [Verify the backup](backup.md) first.
- **Export diagnostics** saves a local snapshot or diagnostic archive to help investigate failures. Review it before sharing.
- **Repair & resume** inspects pending setup and offers the appropriate recovery action.
- **Settings** lets you browse for the installation root and backup folder. Paste a path in the address bar to jump to a hidden folder. Defaults are `%LOCALAPPDATA%\wslctl\instances` and `%LOCALAPPDATA%\wslctl\backups`. **Restore defaults** changes the draft. **Save** applies the folders and network settings to subsequent work.
- Select text and press **Ctrl+C** to copy. Use **Ctrl+V** to paste in editable fields. Dismiss dialogs with Esc or a click outside. The [one-time account summary](ssh.md) needs explicit acknowledgment.

Use a regular Windows account to [verify and open the application](installation.md). The wizard starts in English. Open the language menu in the upper right and select **简体中文** to switch languages. The wizard keeps the current form and task and remembers your choice. The CLI defaults to English independently. Use `--lang zh-CN` for one command.

## Inspect before changing anything

Run these commands from the folder containing `wslctl-cli.exe`.

~~~powershell
.\wslctl-cli.exe doctor --json
.\wslctl-cli.exe instances --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components none --dry-run --json
~~~

A successful diagnostic means the report was collected. Check `prerequisitesMet`, `registered`, `targetEmpty` and the runtime fields. An unknown feature may require the same user to run elevated. The install preview checks arguments and resolves the plan. Check actual disk space, name availability and connectivity separately.

## Choose your path

- Prepare [only the WSL platform](platform.md) and close the wizard once the runtime is ready.
- For a new environment, [choose Debian or another distribution](distributions.md). A managed Debian environment can receive extra tools later.
- After reinstalling Windows, [link an existing VHDX](instances.md) or [restore an archive](backup.md). Preserve the source first.
- For an interrupted job, [resume it](recovery.md) under the original user.

Select [**Settings**](network.md) in the sidebar to configure downloads. **About & credits** near the bottom of the sidebar shows the version, author and acknowledgments. Both pages open in the right pane.

If you need administrator privileges, save your work and select **Run as admin** at the bottom of the sidebar. Verify the program path in UAC and use the same account. Select the intended instance again in the new window. A green **Administrator** indicator replaces the button.
