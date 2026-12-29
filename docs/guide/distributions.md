# Install a distribution

Once the [WSL platform](platform.md) is ready, refresh the online list and confirm the precise name in the **NAME** column, even if there is only one Debian option. A failed, empty or timed out query must be resolved before installing.

## Choose a name and location

`--distribution` names the upstream distribution. `--distro` is the local instance. Use an unused name of 1–64 ASCII letters, digits, dots, hyphens or underscores. Start with a letter or digit and avoid a trailing dot, device names and protected application names. If you omit a new Debian instance name, the installer can generate one. Specify a name explicitly to repeat a preview.

Choose a local fixed disk and an empty or absent folder. Avoid directory links and overlapping instances. Managed Debian's `--install-location` takes a complete folder, while native installation's `--root` takes its parent. The default managed location is `%LOCALAPPDATA%\wslctl\instances\<name>`.

## Review one of these plans

~~~powershell
.\wslctl-cli.exe online --json
.\wslctl-cli.exe install --distribution Debian --distro Debian-work --install-location D:\WSL\Debian-work --user dev --components none --dry-run
.\wslctl-cli.exe install --distribution Debian --distro Debian-min --windows-only --dry-run
.\wslctl-cli.exe install-native --distribution Ubuntu --distro Ubuntu-lab --root D:\WSL --dry-run
~~~

- **Managed Debian** creates a WSL 2 instance and checks the registration, architecture and actual Debian release. Debian 13 corresponds to trixie. A different supported release needs confirmation. Review the account, [APT source](network.md) and [components](software.md). `--components none` still prepares the required base.
- **Distribution only** skips user and software setup. The distribution may prompt for a new user on first launch.
- **Another distribution** uses WSL native installation. Start it from a normal terminal with `wsl.exe -d Ubuntu-lab`, then follow its own prompts. It is an external instance. [SSH key authorization](ssh.md) is a separate action.

After review, replace `--dry-run` with `--yes` for the chosen plan only. List the result with `instances --json`. If registration may have succeeded, [inspect the pending task](recovery.md) before retrying.
