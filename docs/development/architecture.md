# Architecture

All three Windows x64 executables use one Rust planning engine. A binary built for x86-64 Linux musl is embedded into each program. Windows owns the task and registration records. The Linux helper executes a bounded request in the selected guest.

## Module boundaries

| Crate | Responsibility |
| --- | --- |
| `wslctl-app` | Slint wizard, Clap commands, input validation, user messages and JSON output |
| `wslctl-catalog` | Embed and validate the Windows and Debian manifests |
| `wslctl-engine` | Validate targets and users, expand dependencies and order the plan |
| `wslctl-windows` | Check host capabilities, elevate, control WSL and manage instances, keys, network and diagnostics |
| `wslctl-storage` | Serialize writes per account, persist checkpoints and commit verified receipts |
| `wslctl-download` | HTTPS transfers and integrity checks |
| `wslctl-protocol` | Versioned host/guest messages, component IDs, APT state and SSH requests |
| `wslctl-agent` | Guest account, packages, tools, service setup and verification |

## Deployment state

1. `Features` and `Runtime` check Windows capabilities and the WSL runtime. An interrupted update preserves its next action. After platform activation, `Required` runs the updater, `Retry` records a failed attempt and `Verify` rechecks a restart requested by the updater.
2. `Import` validates the live distribution name and a fresh local target. Store the unique registration ID before starting the guest. If registration may have succeeded, stop and inspect before retrying.
3. `Inspect` verifies the registration, path and WSL 2 version, then reads Debian release, codename and architecture. `Verify` repeats identity checks on resume. A distribution-only task skips guest configuration.
4. For managed Debian, `Prepare` reserves the account and checks UID, home and group. `Base` verifies the default login and prepares the system. `Configure` applies selected components and optional full upgrade. `Check` verifies actual results independently.
5. `Complete` commits a receipt and clears the pending task. Partial component success retains the deferred selection for a later addition. An interrupted commit must be reconciled under the account lock.

## Storage and privilege

Windows records are rooted at `%LOCALAPPDATA%\wslctl`. The pending task is bound to SID, version, name and directory. Persist the registration as soon as available. Revalidate before each write. Commit via a synchronized temporary file and a protected rename. Sensitive Git fields use current-user DPAPI across UAC and reboot. Completed receipts omit the protected identity.

The helper is installed at `/opt/wslctl-agent-<version>`. Verify ownership, mode and SHA-256 before invoking it. It accepts matching requests through standard input. Read-only inspection never replaces an installed helper. Debian keeps account and APT data under `/var/lib/wslctl`. Keep APT status on file descriptor 3, drain output independently and record classified results only.

Git credential preferences and Docker sources are per-instance settings. Missing values in older receipts preserve existing configuration. Gitea adds a Docker dependency. Bind the initial password to the account, registration, task and service settings. Keep its DPAPI ciphertext separate from task records until one-time retrieval. Send the password only through standard input during initial configuration. Verify the container, pinned image, mounts and service health before recording success.

## Isolation and recovery

Identify each distribution by registration ID and location. The manager checks for protected application distributions, original linked disks, managed receipts and restored registrations. A linked disk marker reserves its directory before registration. Preserve the corresponding protection from the previous product. Recheck current state on destructive actions, including when a batch continues after an earlier item.

See [security requirements](security.md), [diagnostic fields](../reference/diagnostics.md) and [acceptance cases](testing.md).

## Network and identity checks

The wizard checks the current user's `.wslconfig` and probes a running WSL 2 distribution with `wslinfo --networking-mode` in the background. An explicit verification can start a stopped distribution. The Windows layer checks the mode again before a write. Platform recovery can finish a pending WSL update before probes become available.

Account requests are bound to a distribution registration ID and a local UID. The host checks the user, home directory and current account snapshot before writing. Per-instance ports and managed SSH entries stay separate from external keys. Windows protects the pending credential summary using DPAPI until the user acknowledges it. Clipboard copies and CSV exports contain plaintext and are outside this protection.
