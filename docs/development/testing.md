# Testing and acceptance

On both Windows 10 and 11, test selecting Mirrored, NAT, VirtioProxy / Consomme, None and Bridged. Automatic prefers Mirrored. Cover stopped instances, unknown modes, pending changes, WSL warnings and fallback. Network checks must leave ordinary operations available. Detection and download failures must preserve configuration. Retain the NAT verifier's contract.

Check both languages at 500 × 340 through 3840 × 2160 and 100% through 200% scaling. Verify F11 and Esc from ordinary and maximized windows. Lists should grow, dialogs should handle Esc first, and drafts and progress must survive. Test start and stop under Manage, restart confirmation, concurrent identity changes and partial failures without global WSL shutdown.

Use isolated proxies to observe all four protocols, direct connections, WSL overrides, redirects, failure without bypass, retries and Oh My Zsh updates. Switch targets and stop instances during testing. Check that no distribution is awakened, login sessions inherit no tool proxy and selected package sources persist.

Verify folder selection, live proxy resolution, per-source throughput and stale responses. Test account replacement, disabled login shells, port collisions, root public-key access, key rotation, one-time CSV export and recovery after interruption. Verify that the firewall, third-party SSH entries and other instances are preserved.

Run automated checks in isolation. Only an authorized, recoverable Windows test machine can supply hardware results. The user's successful Windows 11 LTSC install was WSL DevKit. Record wslctl acceptance independently.

On disposable test instances, block the network and test the local WSL installer and four bundled tools. Cover invalid digests, architecture mismatch, same-version reuse, restarts, interrupted transfers and cleanup. Alternate GUIs to check source preferences and test mirror isolation across UIDs. Exercise multiple deferred APT packages, blocked dependencies, exit code 4, repair and account and SSH setup outside Debian.

## Required automated checks

Prepare the [toolchain and resources](index.md), including the MSVC standard library. From the repository root run the following checks. On Linux the shared validation script sets the LLVM flags and bundled helper for cross-checking.

~~~sh
node scripts/ci/setup/resources.mjs
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo check --workspace --all-targets --locked --target x86_64-pc-windows-msvc
pnpm install --frozen-lockfile
pnpm docs:check
pnpm docs:build
~~~

`bash scripts/ci/build/validate.sh` runs the integrated suite including the Windows release build, MSVC-target Clippy and isolated release tests. Never start host management operations as a substitute for fixtures.

- Exercise English and Chinese messages, help, malformed arguments, nested commands, JSON shape and exit codes. Test language changes on the current page, during progress and in confirmation dialogs.
- Test sidebar destinations and selection in both languages. Check that proxy settings, mirror tests and credits open in the right pane. Verify that late test results cannot overwrite a new draft and that returning from settings leaves a failed download awaiting a decision.
- With temporary data, test identity mismatch, conflicting directory, task ownership, concurrent writes, interrupted commits, malformed metadata and tampered backups. Include prior disk markers and copied DevKit records.
- Build from a fresh checkout. Validate the identical helper in all three EXEs, GUI and CLI subsystems, five offline assets in the offline GUI only, README and hashes. Use mock credentials to test a main push, PR isolation, build failure, tag creation and conflicts, denied uploads, duplicate releases and interrupted retries. Check [CI results](../ci/index.md) separately per host.

## Independent Windows checklist

Prepare disposable Windows 10 LTSC 2021 and Windows 11 LTSC 2024 x64 machines with restore points and known inventories. Record the starting state. Use snapshots of suitable failures instead of damaging a working setup.

| Scenario | Evidence to collect |
| --- | --- |
| Host and language | Standard and elevated checks, Chinese path, 960 × 680 window, smaller sizes and display scaling. Preview creates no installation directory. Switch languages without losing the draft |
| Navigation | Check keyboard focus, mouse and keyboard selection in the language menu, dismissal with Esc or an outside click, and the administrator indicator after elevation. Check the bilingual credits against the [naming rules](i18n.md) |
| Proxy settings | Test reset, mirror recommendations, save errors and cancellation. Verify that only a successful save changes preferences and that the installation prompt retains its original choices |
| UAC and restart | Cancel once (130), approve under the same SID and test restart (3), sign-in opt-out, moved program, different account, stale login entry and second UAC |
| Platform update | Verify update → version check → online list. Test default failure, explicit web or MSI retry, an additional reboot, a single Debian result and reuse of a healthy runtime |
| Deployment | Fresh distribution only and configured Debian, name and junction conflicts, low space, interrupted download, pause after registration and continuation without duplicate registration |
| Guest | Check registered path, architecture, release, UID, default login, project directory, systemd, Git, Zsh, SSH listener, local Docker, Compose, Buildx, Node.js and pnpm against the actual plan |
| Git credentials | Check the daily user's default and opt-out with disposable credentials. Preserve root and pre-existing helpers, including URL-specific entries. Check backup exposure |
| Docker mirrors | Exercise Official → China mirrors → Official. Verify the order of DaoCloud, 1ms and Xuanyuan, migration of defaults, unchanged instances and tasks, manual conflicts, interrupted reloads and rollback. Test all three sites from Windows and a running instance, including partial timeouts, total failure and cancellation |
| Gitea | Confirm opt-in and Docker dependency. Test port and container conflicts, digest mismatch, SQLite persistence, interrupted creation, single retrieval across GUI and CLI, mandatory password change, local access, LAN certificate and both ports from a second device |
| Compatibility | Upgrade a compatible prior receipt. Verify that old settings persist until changed explicitly. Resume a supported pending task without adding Gitea |
| APT and recovery | Inspect account conflict, occupied lock, partial transaction, certificate package script failure, declined fallback, deferred dependency and later configuration. Confirm a clean audit and dependency recheck after any approved repair |
| Coexistence | Check original DevKit data, external and protected registrations, SSH identities, linked VHDX protection and other running instances before and after operations |
| Default instance | Select running and stopped targets in My instances and the CLI. Check the green badge against the asterisk in `wsl -l -v` and verify running and sign-in states stay intact. Test preview, cancellation, repeat selection, protected or unverified targets and rejection of registration changes during confirmation |
| Backup and restore | Export selected guests only. Reject interruption, low space and modified archives. Restore a trusted copy with a distinct ID in a fresh directory. Compare sample hashes, permissions, links and application data while isolated |
| Removal | Use disposable copies only. Test invalid confirmations, external consent, default replacement and duplicate names. Verify a failed backup prevents unregistering. Recheck unrelated registrations and restored copies |
| Stale registrations | With a missing-folder fixture, check wizard and CLI preview, exact name, GUID, no-backup consent and default replacement. Verify offline drives, access failures, reappearing directories, linked disks and changed registrations block cleanup. Recheck failed removals, name reuse after success and separate confirmation for purge |
| Diagnostics | Check exit codes and stage transitions. Confirm that private keys, tokens, real identities, proxy URLs and unredacted terminal output are absent |

## Record the result

For each case record the commit, version, executable hashes, Windows build and architecture, starting snapshot, steps, expected and observed behavior, exit code, redacted evidence and retest reference. Use **passed**, **failed** or **unverified**. Report automated checks, publication by platform and Windows tests separately.
