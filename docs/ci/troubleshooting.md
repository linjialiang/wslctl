# CI troubleshooting

| Symptom | Check and recover |
| --- | --- |
| No run | Check the receiving repository, enabled workflow, default branch, event type and tag filter. Only public mirrors build releases. |
| Queued or terminated | Check minutes, runner architecture, parallelism, available RAM, temporary disk and step time limits. Use a larger isolated runner or lower `CARGO_BUILD_JOBS`. |
| APT, Rust, npm or fnm download fails | Check outbound HTTPS, proxy, CA trust and [mirrors](build-environment.md). For fnm, recheck the catalog digest and stage the trusted original ZIP in a fresh worker cache. |
| Missing target or resource compiler | Check `rustup target list --installed`, `llvm-rc`, `llvm-ar`, `clang` and `x86_64-w64-mingw32-windres`. Repeat setup on a disposable worker. |
| Missing agent or invalid PE | Rebuild the musl agent and both x64 binaries in one checkout with `bash scripts/ci/build/windows.sh`. Keep `CARGO_TARGET_DIR` consistent. |
| HTTP 401/403 | Check the job identity, release write scope and protected tag rules. Confirm artifact size limits. |
| Tag or checksum conflict | Compare the receiving tag, source commit, Cargo version, release notes and digests. Stop on mismatching bytes. Use a reviewed new version for changed content. |

## Interrupted uploads

The uploader checks existing files before adding missing ones, retries interrupted transfers up to three attempts with the same local files, and verifies every download. Use the retained GitHub build with **Re-run failed jobs**. On Gitee or CNB keep the original job's `dist/` in its isolated workspace while investigating. A new run may generate different binary hashes. If any existing attachment differs, leave the old release intact and issue a corrected version. Do not reuse a tag for another commit.

When reporting a problem, include the site, run ID, tag, build stage, HTTP status and sanitized error. Remove credentials, private paths and temporary URLs. [Release steps](release.md)
