# Coding standards

## Before a change

Use Simplified Chinese for handoffs. Read the README, [architecture](architecture.md) and [test plan](testing.md). Verify the repository, branch, worktree and authorizations. After the first commit, branch from `main` using `feature/*`, `fix/*`, `docs/*` or `refactor/*`. Keep the former project's history separate. Obtain explicit authorization for commits, remote binding, pushes and tags.

## Implementation

- Implement installation and management in Rust. Pass arguments directly to system executables. Shell command composition and installation dependencies on AI, Python, Bash or PowerShell are prohibited. CI scripts prepare isolated build environments.
- Keep manifest, CLI and GUI planning in one engine. Validate input before allocating resources or asking for elevation. Preserve machine-readable IDs and exit codes across translations.
- Update the matching handbook pages and regression tests with any change to a manifest, protocol or error path. Include historical input, interruption and retry cases where applicable.
- Keep platform-specific unsafe operations inside the native API boundary. Explain the invariants at each operation. Review credentials, permissions, deletion, network effects and multi-instance isolation under [security rules](security.md).

## Delivery

Run focused tests during development and [all required checks](testing.md) before delivery. Compare the approved plan and final diff separately from implementation. Report gaps, exception paths, compatibility, automated evidence and hardware results. Mark missing Windows verification explicitly. See the [AI collaboration rules](ai.md) and [release workflow](../ci/release.md).
