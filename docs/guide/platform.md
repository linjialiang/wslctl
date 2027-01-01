# WSL platform and restarts

The wizard checks the WSL runtime for the signed-in account. The compatibility baseline is **2.5.9**. A working runtime at or above that version can be reused. A missing runtime needs installation, an older one needs updating, and an unknown result requires investigation.

## Prepare the platform

Preparing the platform alone creates no instance. Elevate with the same account when prompted.

1. **Windows features**. Save work for all users before enabling Windows Subsystem for Linux and Virtual Machine Platform. Restart Windows if requested.
2. **WSL runtime**. Install or update WSL or reuse a compatible version. After verification, refresh Microsoft’s online distribution list. Steps 3 and 4 install a distribution and configure Debian developer tools.

~~~powershell
.\wslctl-cli.exe prepare-wsl --dry-run --json
.\wslctl-cli.exe prepare-wsl --yes
.\wslctl-cli.exe online --json
~~~

Run the write command from an administrator terminal only after review. Wait until preparation and any required restart are complete before running `online`.

## Prepare the runtime offline

Choose one matching package. These links point to the original files pinned for offline verification. The release attachment `README.md` includes their digests. For later releases, check [Microsoft’s latest stable WSL release](https://github.com/microsoft/WSL/releases/latest).

| Microsoft download | When to choose it |
| --- | --- |
| [x64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.x64.msi) | Intel or AMD x64 Windows. Smaller download for an x64 machine |
| [ARM64 MSI](https://github.com/microsoft/WSL/releases/download/3.0.5/wsl.3.0.5.0.arm64.msi) | Manual installation on Windows on Arm. wslctl itself runs on Windows x64 |
| [x64 + ARM64 MSIXBundle](https://github.com/microsoft/WSL/releases/download/3.0.5/Microsoft.WSL_3.0.5.0_x64_ARM64.msixbundle) | Keep one file for both architectures. wslctl uses only the x64 installer in the bundle |

Keep the original MSIXBundle or x64 MSI filename and put it next to `wslctl-offline.exe`. At step 2, choose **WSL bundle next to this app** or **Browse for an MSI or MSIXBundle…**. Only the offline wizard offers this workflow. It verifies the file and x64 installer before installation. If verification fails, check the package origin and architecture.

The Microsoft installer is separate from the wizard. After WSL is ready, link a local disk or connect to refresh the catalog when you need a new distribution. Windows feature installation and system trust checks can still require a connection.

## After a reboot

Keep the original executable in place. With automatic continuation enabled in the wizard, sign back in to the same account and review UAC. On the default system route without a proxy, the updater runs `wsl.exe --update` in its own console, checks `wsl.exe --version` and then queries `wsl.exe --list --online`. Wait for the console to close. If the updater requests a second reboot, the next run verifies its result.

The CLI does not schedule automatic continuation. If `management.restartRequired` is true, restart and repeat `prepare-wsl --yes` for standalone preparation. For a saved installation use `resume --yes` instead. If Windows offers to install WSL on a keypress, close that prompt and return to the wizard.

With a system proxy, a manual proxy or explicit Direct mode, wslctl uses your [network settings](network.md) to download and verify the official x64 MSI, then verifies the installed runtime. The same route handles catalog and distribution downloads with pinned digests. Setup does not fall back to Microsoft Store or the native Web downloader.

## Recover a failed update

Check operating system update policy, Microsoft Store access and network connectivity. Retry the default path first. On the default system route without a proxy, to request web download explicitly, use `prepare-wsl --update --web-download --yes`. For an installation task use `resume --web-download --yes`.

An official x64 Microsoft MSI can also be selected with `--wsl-msi github` or by supplying its full local path. The file must pass size, digest, publisher and Windows trust checks. Network access may still be needed. Select only one of `--wsl-msi` and `--web-download`. A verification failure blocks the distribution query.

See [runtime diagnostics](../reference/diagnostics.md) and [Microsoft's WSL commands](https://learn.microsoft.com/en-us/windows/wsl/basic-commands).
