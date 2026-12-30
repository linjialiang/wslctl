# Download and installation

## Check the host

Use Windows 10 or 11 x64, build 19041 or later, with hardware virtualization. Allow at least 4 GiB free on the system drive and at the target. Leave additional room for downloads, software and backups. Initial installation requires network access. The executable files contain the Linux helper. Running them requires neither a language runtime nor an AI service.

## Verify the release

1. Open the **Releases** page in the wslctl repository on GitHub, Gitee or CNB. Select the intended version. Pre-release labels such as `alpha` identify builds under test.
2. Download `wslctl-<version>-windows-x64.zip` and `SHA256SUMS` from that same platform and release. Use the downloadable build assets. The platform's source snapshot contains code.
3. Compare the full ZIP digest in a Windows terminal. For 0.1.0-rc.2, run the first command below. After a match, extract into a private, stable folder. Run the last two commands in that folder. Match each digest to the correct file.
4. Stop if the source or digest cannot be verified. The first build is unsigned. Use an authorized, recoverable test machine for validation.

~~~powershell
certutil -hashfile wslctl-0.1.0-rc.2-windows-x64.zip SHA256
certutil -hashfile wslctl.exe SHA256
certutil -hashfile wslctl-cli.exe SHA256
~~~

A checksum establishes consistency with the chosen manifest. Verify that the account, repository and version are the ones you intended. Keep `BUILD.txt` when filing a report.

## Start the program

Double-click `wslctl.exe` for the wizard. Use `wslctl-cli.exe` for a terminal, standard input, exit codes or JSON. If you downloaded the two executables separately, verify both and keep them together. CLI sign-in startup uses the neighboring GUI program.

Start with [host diagnostics](index.md). Review [platform changes](platform.md) before authorizing them. To move the programs later, finish pending tasks and disable per-instance sign-in startup first, then enable it again at the new location.
