# Automatic Windows releases

Each public host builds and publishes from a push to its own `main`. A Git tag identifies a commit. The **Release** for that tag holds the downloadable EXEs. The workflow creates both. No separate tag push is needed.

## Prepare a version

1. Complete the [one-time setup](index.md) on all three hosts. Review the changelog, translations, migration rules and [acceptance records](../development/testing.md). The first candidate is `0.1.0-rc.1`.
2. Set `workspace.package.version` in `Cargo.toml`. Run `cargo metadata --format-version 1 > /dev/null` and check that `Cargo.lock` reflects the new version for all eight workspace packages. Use `0.1.0-alpha.1`, `0.1.0-beta.1` or `0.1.0-rc.1` for a prerelease. After acceptance, use `0.1.0` for a separate stable release.
3. Run the [isolated checks](build-environment.md). After approval, merge the PR into [GitHub](github.md) `main` and verify the release. Merging can change the commit SHA. Sync the resulting GitHub `main` commit to [CNB](cnb.md) and [Gitee](gitee.md). Wait for all three hosts to finish before advancing the branch.
4. Check each site's run and **Releases** page. Record the tag, commit, release URL and file digests. The tag `v0.1.0-rc.1` must resolve to the same commit on all sites. Independent builds can have different checksums.

## What the workflow does

- Runs tests, builds Windows x64, checks the embedded Linux helper and packages the exact event commit. A failure here prevents tag creation.
- For a new version, checks the remote `main` tip, creates `v<version>` at the full event SHA, and reads back the tag before creating the release.
- Uploads the two executables and ZIP followed by `SHA256SUMS`. Downloads each file and compares it with the build. Look for `Verified 4 downloads`.
- For an existing release, checks the published files against that site's manifest and skips further writes if complete. An unfinished release can only resume from its original commit with matching files. A conflict stops publication. The final log line links to the release. See [recovery](troubleshooting.md).

## Check the downloads

Download `wslctl.exe`, `wslctl-cli.exe`, `wslctl-0.1.0-rc.1-windows-x64.zip` and `SHA256SUMS` from the same release into an empty directory. The ZIP contains both unsigned programs, the bilingual handbook, the MIT license, third-party notices, the corresponding fnm source and `BUILD.txt`.

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-0.1.0-rc.1-windows-x64.zip
unzip -p wslctl-0.1.0-rc.1-windows-x64.zip BUILD.txt
~~~

Compare the version and source SHA with the approved commit. Verify the extracted programs again using the [Windows instructions](../guide/installation.md). Record hardware acceptance separately from build and download checks.
