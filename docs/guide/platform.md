# WSL platform and restarts

The wizard checks the WSL runtime for the signed-in account. The compatibility baseline is **2.5.9**. A working runtime at or above that version can be reused. A missing runtime needs installation, an older one needs updating, and an unknown result requires investigation.

## Prepare the platform

Open the installation wizard, elevate as the same account if prompted and select the source. Preparing WSL alone creates no distribution. Save work across the machine first. Windows feature changes affect all users.

~~~powershell
.\wslctl-cli.exe prepare-wsl --dry-run --json
.\wslctl-cli.exe prepare-wsl --yes
.\wslctl-cli.exe online --json
~~~

Run the write command from an administrator terminal only after review. Wait until preparation and any required restart are complete before running `online`.

## After a reboot

Keep the original executable in place. With automatic continuation enabled in the wizard, sign back in to the same account and review UAC. On the default system route without a proxy, the updater runs `wsl.exe --update` in its own console, checks `wsl.exe --version` and then queries `wsl.exe --list --online`. Wait for the console to close. If the updater requests a second reboot, the next run verifies its result.

The CLI does not schedule automatic continuation. If `management.restartRequired` is true, restart and repeat `prepare-wsl --yes` for standalone preparation. For a saved installation use `resume --yes` instead. If Windows offers to install WSL on a keypress, close that prompt and return to the wizard.

With a system proxy, a manual proxy or explicit Direct mode, wslctl uses your [network settings](network.md) to download and verify the official x64 MSI, then verifies the installed runtime. The same route handles catalog and distribution downloads with pinned digests. Setup does not fall back to Microsoft Store or the native Web downloader.

## Recover a failed update

Check operating system update policy, Microsoft Store access and network connectivity. Retry the default path first. On the default system route without a proxy, to request web download explicitly, use `prepare-wsl --update --web-download --yes`. For an installation task use `resume --web-download --yes`.

An official x64 Microsoft MSI can also be selected with `--wsl-msi github` or by supplying its full local path. The file must pass size, digest, publisher and Windows trust checks. Network access may still be needed. Select only one of `--wsl-msi` and `--web-download`. A verification failure blocks the distribution query.

See [runtime diagnostics](../reference/diagnostics.md) and [Microsoft's WSL commands](https://learn.microsoft.com/en-us/windows/wsl/basic-commands).
