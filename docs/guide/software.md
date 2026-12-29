# Software and developer tools

The managed Debian base prepares a daily account, `~/project`, sudo group membership, systemd and the WSL default user. A new password starts locked. Set it interactively in the distribution if needed. Account setup may restart the selected instance.

## Choose components

Use `list --json` to see the exact component IDs, groups and recommendations. Recommendations and selection controls apply to the current tab. The wizard initially selects no extras. Interactive CLI `--profile base` and `configure` without a component list use the full base plan. Request only what you need.

~~~powershell
.\wslctl-cli.exe list --json
.\wslctl-cli.exe install --distro Debian-work --user dev --components zsh,eza --dry-run
.\wslctl-cli.exe install --distro Debian-work --user dev --components pnpm --dry-run
~~~

| Selection | Effect |
| --- | --- |
| Oh My Zsh | Pulls in Git and Zsh. Suggestions and highlighting require Zsh |
| Git | Prompts for commit name and email. Use `--git-identity-stdin` for one JSON line with `name` and `email` in automation |
| SSH | Installs the service. Authorize [Windows login keys](ssh.md) separately |
| Compose or Buildx | Requires the local Docker Engine. Joining the docker group grants root-equivalent access |
| pnpm | Requires Node.js LTS, which in turn requires fnm |
| Full Debian upgrade | Runs last. APT simulates first and rejects removal. Existing changes are kept when a later step fails |

## Add missing components

Select one managed instance in software management. Review installed, deferred and newly requested components. Previously verified items stay locked. Enter the Git identity again if requested. Inspect with `check --distro Debian-work --profile base --user dev --json`. For an approved addition, run `configure --distro Debian-work --user dev --components git` and follow the prompts.

If a download fails, a verified local resource may be offered. You may retry, defer an eligible optional item or pause. Deferring fnm also defers Node.js and pnpm. Deferring Git requires a separate decision to use bundled Oh My Zsh with Git plugins disabled. A failed Oh My Zsh update keeps the previous version.

Exit code `4` means partial completion. Inspect `componentResults` and `deferredComponents`, then return to software management. Required packages and identity or integrity failures must be [resolved before continuing](recovery.md).
