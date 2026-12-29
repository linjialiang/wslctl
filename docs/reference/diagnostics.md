# Reports and exit codes

~~~powershell
.\wslctl-cli.exe diagnostics --snapshot --json
.\wslctl-cli.exe diagnostics --json
~~~

The first command exports saved progress without calling WSL or DISM. The second collects current host, virtualization, runtime and anonymized distribution data. Both create report files under the current Windows account. For help, provide the build, relevant operation, stage and error code. Review exported content and paths before sharing. Never send a key, raw task directory, unredacted log or distribution backup.

## Read the result

| Exit code | Meaning | Action |
| --- | --- | --- |
| 0 | Request completed | Check the requested scope and individual diagnostic results |
| 1 | Operation failed | Inspect `stage` and `errorCode`, preserve state |
| 2 | Invalid arguments, authorization or unsupported request | Review language and subcommand help |
| 3 | Restart required | Restart Windows, sign back in and follow [platform recovery](../guide/platform.md) |
| 4 | Partial completion | Check `deferredComponents` and `componentResults`, then add missing software |
| 130 | Cancelled or interrupted | Verify the last completed step before retrying |

Read `ok`, `code` and `rebootRequired` together. Management commands place results under `management`. Inspect `management.results` for each batch item. Use `windows.runtimeAction` and `windows.runtime` for host diagnosis and `management.runtimeAction` for platform preview.

## Find the failing step

- In `installation.json` match the operation and elapsed time. Inspect `runtimeUpdateExitCode`, `runtimeUpdateVerified` and `runtimeVersion` before diagnosing online-list failures.
- For optional packages, check the transfer source, the last attempt and the component's recorded result. A progress event alone cannot prove completion.
- For APT, check `aptResult.phase`, package name when known, and APT, dpkg and script exit codes separately. Use `guestHealth` to inspect disk space, package status, dependency checks and audit results.
- In `recovery.json` compare the current task state with historical events. Missing evidence means an unverified step. See [recovery actions](../guide/recovery.md).
