# Automatic Windows releases

**Stable releases and release candidates both get Windows EXEs automatically.** GitHub, Gitee and CNB each build on a push to their own `main`, using `workspace.package.version` from the committed `Cargo.toml`. When a new version passes checks, the workflow creates the tag and **Release** and uploads both EXEs, the ZIP and the checksums. No separate tag push is needed. Internal Gitea stores source only.

## Increment RC numbers automatically

Enable the hooks once per clone from the repository root. They require Git, Bash and awk. Run `git config --show-origin --get core.hooksPath` and inspect `.git/hooks/` first. If you use custom hooks, integrate them before changing the path. Otherwise run the following command.

~~~sh
git config --local core.hooksPath .githooks
~~~

Stage changes with `git add`, then run `git commit`. The hook examines the staged changes to decide whether to advance the version, for example from `0.1.0-rc.3` to `0.1.0-rc.4`. All three hosts use the version in that commit.

- Changes to `crates/`, `assets/`, `catalog/`, `locales/`, `templates/`, `.cargo/` or the root `Cargo.toml`, `Cargo.lock` or `rust-toolchain.toml` trigger an increment.
- Changes to GitHub workflows in `.github/workflows/`, CNB's `.cnb.yml`, Gitee workflows in `.workflow/`, scripts and assets in `scripts/ci/`, `.githooks/` or `scripts/release-version.sh` also trigger an increment. Each commit advances the RC only once.
- Changes limited to documentation, ignore rules, `crates/*/tests/` or `*.test.mjs` tests under `scripts/ci/` keep the version. Rerunning a workflow for the same commit keeps the version too.
- The hook updates and stages `Cargo.toml`, `Cargo.lock` and the list of compatible versions in `crates/engine/src/compatible-releases.txt` together. The hook stops if these files have unstaged edits or if you try a partial commit with `git commit <path>`.
- Two branches may independently pick the same RC. When that happens during a local merge, the hook stages the next RC and pauses the merge. After `Updated the merge version`, review `git diff --cached` and run `git commit` to complete the merge.
- Check the target `main` version before merging. Web edits, clones without the hook and concurrent branches can reuse a version. If needed, run `bash scripts/release-version.sh rc` on the latest base. Review and stage all three files and the changelog, then commit the new RC. The hook preserves an explicit version change.

## Publish a stable release

1. Complete the [one-time setup](index.md) on all three hosts and confirm the RC passed [acceptance](../development/testing.md). Create a release branch from the reviewed RC commit with a clean working tree. From the repository root, promote the candidate, for example `0.1.0-rc.3` to `0.1.0`.

~~~sh
bash scripts/release-version.sh stable
git diff
~~~

2. The `stable` and `rc` commands only edit the three version files above. Check all eight workspace package versions, the compatibility list, translations and migration rules. Update `CHANGELOG.md`. Run the [isolated checks](build-environment.md) and obtain approval before committing.

~~~sh
cargo metadata --locked --format-version 1 > /dev/null
git add Cargo.toml Cargo.lock crates/engine/src/compatible-releases.txt CHANGELOG.md
git diff --cached
git commit -m "release: v0.1.0"
~~~

3. Merge the PR into [GitHub](github.md) `main`. PR runs only validate the build. After merging, verify the stable tag `v0.1.0` and all four attachments. Confirm the release has no prerelease flag. Merging can change the SHA. Sync the resulting GitHub `main` commit to [CNB](cnb.md) and [Gitee](gitee.md).
4. Wait for all three hosts to finish before advancing `main`. Record the tag, commit, release URL and digests for each host. Tags must resolve to the same commit. Independent builds can have different checksums.

Only RC numbers advance automatically. Select stable, alpha and beta versions manually. To start the next cycle, set a new version such as `0.1.1-rc.1`, run `cargo metadata --format-version 1 > /dev/null` to update the lockfile and review compatibility again.

The compatibility list covers completed installation receipts, Linux agent markers and diagnostic snapshots. Review the list and add migration tests when changing these formats. Unfinished installations still follow their own migration rules.

## What the workflow does

- Runs tests, builds Windows x64, checks the embedded Linux helper and packages the exact event commit. A failure here prevents tag creation.
- For a new version, checks the remote `main` tip, creates `v<version>` at the full event SHA, and reads back the tag before creating the release.
- Uploads the two executables and ZIP followed by `SHA256SUMS`. Downloads each file and compares it with the build. Look for `Verified 4 downloads`.
- For an existing release, checks the published files against that site's manifest and skips further writes if complete. An unfinished release can only resume from its original commit with matching files. A conflict stops publication. The final log line links to the release. See [recovery](troubleshooting.md).

## Check the downloads

For the example stable release `v0.1.0`, download `wslctl.exe`, `wslctl-cli.exe`, `wslctl-0.1.0-windows-x64.zip` and `SHA256SUMS` from the same release into an empty directory. The ZIP contains both unsigned programs, the bilingual handbook, the MIT license, third-party notices, the corresponding fnm source and `BUILD.txt`.

~~~sh
sha256sum --check SHA256SUMS
unzip -t wslctl-0.1.0-windows-x64.zip
unzip -p wslctl-0.1.0-windows-x64.zip BUILD.txt
~~~

Compare the version and source SHA with the approved commit. Verify the extracted programs again using the [Windows instructions](../guide/installation.md). Record hardware acceptance separately from build and download checks.
