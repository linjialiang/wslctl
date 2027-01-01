# CI troubleshooting

| Symptom | Check and recover |
| --- | --- |
| No release run | Check that the **public** repository received a push on `main`. Enable its release pipeline and remove any old tag filter. PRs and GitHub manual validation do not publish. |
| GitHub build artifact only | In **Windows release**, inspect **Check main branch protection** and **build** separately. If protection failed, enable the rule and verify it on the next PR merge. If **publish** failed, check `contents: write` and tag creation permissions. |
| Build succeeded with `Skipping … already published` | All five downloads passed verification. Compare the tagged commit in the log with the current commit. If a new commit reused an RC, check `core.hooksPath` in the originating clone and [commit the next RC](release.md#increment-rc-numbers-automatically). Rerunning the old commit keeps the same version. |
| Remote main has moved | Compare the trigger SHA to the public branch tip. Inspect the latest run and confirm all three hosts received the same commit. |
| Queued or terminated | Check minutes, runner architecture, parallelism, available RAM, temporary disk and step time limits. Use a larger isolated runner or lower `CARGO_BUILD_JOBS`. |
| APT, Rust, npm or fnm download fails | Check outbound HTTPS, proxy, CA trust and [mirrors](build-environment.md). For fnm, recheck the catalog digest and stage the trusted original ZIP in a fresh worker cache. |
| Missing target or resource compiler | Check `rustup target list --installed`, `llvm-rc`, `llvm-ar`, `clang` and `x86_64-w64-mingw32-windres`. Repeat setup on a disposable worker. |
| Missing agent or invalid PE | Rebuild the musl agent and all three x64 binaries in one checkout with `bash scripts/ci/build/windows.sh`. Keep `CARGO_TARGET_DIR` consistent. |
| HTTP 401 or 403 | For 401, check whether the job has a valid token. For 403, check the repository, release permissions and protected tag rules. |
| HTTP 404 | A tag or release lookup can return 404 before first publication. For other requests, verify the repository path, access and asset identity. |
| CNB HTTP 406 | Check the failed operation and the [CNB API headers](cnb.md). If the log stops after `Checking` and before `Creating` on a new version, inspect the tag, release and `main` lookups. A 406 does not establish that the tag is absent. |
| HTTP 429, temporary 5xx or timeout | Reads have limited retries. Respect the rate limit and check service availability. If a write was interrupted, verify remote state before [resuming](#interrupted-uploads). |
| Tag or checksum conflict | Compare the receiving tag, source commit, Cargo version, release notes and digests. Stop on mismatching bytes. Use a reviewed new version for changed content. |

## Gitee Go release logs

Sign in to the repository and open **wslctl Windows release** for the push SHA. If there is no run, check the [release trigger](gitee.md#first-setup). If the job ran, check the first error in the last `[gitee/release]` stage, the final exit code and the platform's termination reason.

| Stage or operation | What to check |
| --- | --- |
| `Check release credentials` | Check that `ref_variable` references only the encrypted common variable `WSLCTL_GITEE_TOKEN` and the release job can read it. Remove any same-named local variable. Enter the raw token without whitespace, a prefix or a variable reference. Check `variables.WSLCTL_GITEE_REPO.default` in the [release configuration](gitee.md#first-setup). |
| Container shows 1C2G or `Below 2C4G` | Check the [task resources](gitee.md#build-resources-and-downloads) in the YAML for the triggering commit. In each `build@gcc` task, confirm **通知与高级设置 → 任务运行时环境** shows 2C4G. If a quota reads `unknown` or `unlimited`, use the Gitee container header to check the allocation. |
| `Prepare Linux toolchain` | APT `Get:` lines mean the container has started. Compare probe speeds, elapsed times and mirror switches in `[gitee/apt]`. A probe value of `0 B/s` means no valid sample. Long gaps alone do not establish a timeout. If every mirror is slow, check outbound connectivity or try a [self-managed worker](gitee.md#build-resources-and-downloads). |
| Rust, Cargo, Node.js or pnpm setup | Compare the source and exit code in `[gitee]` with the [mirror order and overrides](build-environment.md#caches-and-mirrors). For an explicit source, check its configuration and connectivity. For a verification failure, check the trusted archive, CA certificates or lockfile before retrying. If an offline build lacks a package, rerun setup with the same lockfiles and worker caches. |
| Job terminated | Check the platform message for the 120-minute task limit, cancellation or exhausted build quota. For `Killed` or exit 137 during compilation, look for memory metrics or an `OOMKilled` event before attributing it to memory exhaustion. |
| `Check push, repository and checkout` | Verify the push to `main`, the full commit SHA, a clean checkout and the exact `owner/repository` path. Leave PR and tag events out of the release pipeline. |
| `Verify resources and CI scripts` | For fnm download timeouts (curl exit 28), check the selected source, any `WSLCTL_FNM_URL` override and whether the run uses the commit containing the [offline ZIP](build-environment.md#fnm-archive). For missing files or digest failures, check the selected cache or checkout against the pinned version and restore a verified original in a clean workspace. |
| `Validate and cross-compile` or `Package and verify Windows files` | Fix the first failed test, build or package check. Tag creation has not started. |
| `Create tag` or `Create release` | For HTTP 400 or 415 check the JSON fields and content type. For 409 or 422 check the existing tag SHA and release identity before retrying. Never move the tag. |
| `Upload` or `Download` | Check attachment permissions, quota and the release ID. Keep the original files for recovery. |

Redact the log before sharing the stage, elapsed time, failed operation, exit code and HTTP status. Omit environment dumps, remote URLs, authorization headers, raw API responses and signed download links.

## Interrupted uploads

For a missing Gitee release candidate, follow the [historical recovery steps](gitee.md#recover-historical-prereleases) before retriggering publication.

If only one site fails, recover that site from the original commit. Keep the other releases intact. The uploader checks existing files before adding missing ones, retries interrupted transfers up to three attempts with the same local files, and verifies every download. Use the retained GitHub build with **Re-run failed jobs**. On Gitee or CNB keep the original job's `dist/` in its isolated workspace while investigating. A new run may generate different binary hashes. If any existing attachment differs, leave the old release intact and issue a corrected version. Do not reuse a tag for another commit.

When reporting a problem, include the site, run ID, tag, stage, failed operation, exit code, HTTP status if available and sanitized error. Remove credentials, private paths and temporary URLs. [Release steps](release.md)
