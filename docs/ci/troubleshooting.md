# CI troubleshooting

| Symptom | Check and recover |
| --- | --- |
| No release run | Check that the **public** repository received a push on `main`. Enable its release pipeline and remove any old tag filter. PRs and GitHub manual validation do not publish. |
| GitHub build artifact only | Check the **Windows release** run. Protect `main` before pushing, allow `contents: write` for **publish** and allow the job to create version tags. |
| Version skipped | The release already has all four files. Update the Cargo version and lockfile for a new release. |
| Remote main has moved | Compare the trigger SHA to the public branch tip. Inspect the latest run and confirm all three hosts received the same commit. |
| Queued or terminated | Check minutes, runner architecture, parallelism, available RAM, temporary disk and step time limits. Use a larger isolated runner or lower `CARGO_BUILD_JOBS`. |
| APT, Rust, npm or fnm download fails | Check outbound HTTPS, proxy, CA trust and [mirrors](build-environment.md). For fnm, recheck the catalog digest and stage the trusted original ZIP in a fresh worker cache. |
| Missing target or resource compiler | Check `rustup target list --installed`, `llvm-rc`, `llvm-ar`, `clang` and `x86_64-w64-mingw32-windres`. Repeat setup on a disposable worker. |
| Missing agent or invalid PE | Rebuild the musl agent and both x64 binaries in one checkout with `bash scripts/ci/build/windows.sh`. Keep `CARGO_TARGET_DIR` consistent. |
| HTTP 401/403 | Check the job identity, release write scope and protected tag rules. Confirm artifact size limits. |
| Tag or checksum conflict | Compare the receiving tag, source commit, Cargo version, release notes and digests. Stop on mismatching bytes. Use a reviewed new version for changed content. |

## Interrupted uploads

If only one site fails, recover that site from the original commit. Keep the other releases intact. The uploader checks existing files before adding missing ones, retries interrupted transfers up to three attempts with the same local files, and verifies every download. Use the retained GitHub build with **Re-run failed jobs**. On Gitee or CNB keep the original job's `dist/` in its isolated workspace while investigating. A new run may generate different binary hashes. If any existing attachment differs, leave the old release intact and issue a corrected version. Do not reuse a tag for another commit.

When reporting a problem, include the site, run ID, tag, build stage, HTTP status and sanitized error. Remove credentials, private paths and temporary URLs. [Release steps](release.md)
