# Release workflow

## Prepare a version

1. Choose a version in the form `0.1.0`, `0.1.0-alpha.1`, `0.1.0-beta.1` or `0.1.0-rc.1`. Update `workspace.package.version` in `Cargo.toml` and refresh the workspace entries in `Cargo.lock`. Review the changelog, language resources, migration rules and [acceptance records](../development/testing.md).
2. Complete a clean [isolated build](build-environment.md). Commit and push only after authorization. Source history contains code, documentation, manifests, original assets and CI configuration. The build writes packages to ignored `dist/`.
3. After review, the publishing computer sends the same `main` commit and its matching tag, for example `v0.1.0`, to the configured [GitHub](github.md), [Gitee](gitee.md) and [CNB](cnb.md) repositories. An ordinary branch run validates the build. A `v*` tag starts the release path. The Cargo version must match the tag exactly.
4. Check each site's job and public release independently. Alpha, beta and RC tags generate prereleases. Record the tag, commit, platform, toolchain and resulting file digests.

## Check the downloads

Expect `wslctl.exe`, `wslctl-cli.exe`, `wslctl-0.1.0-windows-x64.zip` and `SHA256SUMS` for the example tag. The ZIP includes both executables, the bilingual Markdown handbook, `BUILD.txt`, third-party notices and corresponding fnm source. The current Windows binaries are unsigned.

Download the four files into one empty folder from the same publisher. In a Linux terminal run:

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-0.1.0-windows-x64.zip
unzip -p wslctl-0.1.0-windows-x64.zip BUILD.txt
~~~

Compare source and tag with the approved commit and verify the extracted executables again. See [Windows verification](../guide/installation.md). Record actual Windows hardware tests separately from cross-compilation and cloud downloads. [Failure handling](troubleshooting.md)
