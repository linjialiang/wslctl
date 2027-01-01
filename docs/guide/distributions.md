# Install a distribution

Once the [WSL platform](platform.md) is ready, refresh the online list and confirm the precise name in the **NAME** column, even if there is only one Debian option. A failed, empty or timed out query must be resolved before installing.

## Choose a name and location

`--distribution` names the upstream distribution. `--distro` is the local instance. Use an unused name of 1–64 ASCII letters, digits, dots, hyphens or underscores. Start with a letter or digit and avoid a trailing dot, device names and protected application names. If you omit a new Debian instance name, the installer can generate one. Specify a name explicitly to repeat a preview.

Choose a local fixed disk and an empty or absent folder. Avoid directory links and overlapping instances. Managed Debian's `--install-location` takes a complete folder, while native installation's `--root` takes its parent. Use Settings to change the install root for future tasks. The default managed location is `%LOCALAPPDATA%\wslctl\instances\<name>`.

## Review one of these plans

~~~powershell
.\wslctl-cli.exe online --json
.\wslctl-cli.exe install --distribution Debian --distro Debian-work --install-location D:\WSL\Debian-work --user dev --components none --dry-run
.\wslctl-cli.exe install --distribution Debian --distro Debian-min --windows-only --dry-run
.\wslctl-cli.exe install-native --distribution Ubuntu --distro Ubuntu-lab --root D:\WSL --dry-run
~~~

- **Managed Debian** creates a WSL 2 instance and checks the registration, architecture and actual Debian release. Debian 13 corresponds to trixie. A different supported release needs confirmation. Review the account, [APT source](network.md) and [components](software.md). `--components none` still prepares the required base.
- **Distribution only** skips user and software setup. The distribution may prompt for a new user on first launch.
- **Another distribution** uses WSL native installation. After first-run initialization, [create accounts, set passwords and keys, and configure SSH](ssh.md) manually on these external instances. Debian developer tools and per-user mirror setup are skipped.

After review, replace `--dry-run` with `--yes` for the chosen plan only. List the result with `instances --json`. If registration may have succeeded, [inspect the pending task](recovery.md) before retrying.

## Accounts and SSH in the wizard

For managed Debian, choose a default username and enter any additional users separated by commas. The wizard generates a random password for each new user and preserves existing passwords. A local root password is optional. **Enable SSH shortcuts** is selected by default and sets up keys and aliases on supported distributions. The default port is 22. Choose a free alternative if another service uses it. Root uses key-only SSH authentication. If the distribution requires first-run setup, run `wsl.exe -d Ubuntu-lab` with the correct instance name in a regular terminal. Complete the prompts and return to **Accounts**.

The completion panel lists accounts, key paths and commands such as `ssh debian-work-dev`. Only passwords assigned during this setup are available. Copy a field, copy everything or export a CSV before clicking **I understand**. If setup is interrupted, open My instances to review unacknowledged credentials. Acknowledging clears the temporary credentials.

**The CSV contains plaintext passwords.** Save it in a private location. The export excludes private key contents and key passphrases. Cells prefixed with `base64:` use reversible encoding to prevent spreadsheet formulas. For CLI installations use the separate [account commands](ssh.md) to configure users, passwords and keys.
