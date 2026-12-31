# Gitee Go

Use the Gitee repository's **Gitee Go** service and its managed `build@gcc` Linux environment. Gitee Go loads the project files in `.workflow/`. Publishing uses Gitee OpenAPI v5.

## First setup

1. In the target repository, open **Gitee Go / 流水线** and activate it. If prompted, complete the account verification and check the organization's build-minute balance. Select the existing or custom configuration. Creating pipelines from a template can add a commit. [Activation guide](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. Protect `main` and enable both reviewed files in the pipeline editor. Set `.workflow/validate.yml` to PRs targeting `main` only. Set `.workflow/release.yml` to pushes matching `main` exactly. Remove the old tag filter and disable any duplicate tag pipeline. [Trigger settings](https://help.gitee.com/gitee-go/pipeline/trigger)
3. Revoke any token exposed in YAML or logs. Issue a fresh token with the `projects` scope for a maintainer who can create `v*` tags and releases in this repository.
4. In Gitee Go, set the encrypted common variable `WSLCTL_GITEE_TOKEN` to the raw token. The publisher adds `Bearer`. Only the release pipeline should reference this variable via `ref_variable`. Keep the token out of YAML and remove any pipeline variable with the same name. Restrict edits, manual runs and secret access to trusted maintainers. Never expose credentials to PRs. [Pipeline parameters](https://help.gitee.com/gitee-go/pipeline/parameter)
5. In `.workflow/release.yml`, `variables.WSLCTL_GITEE_REPO` is a `TEXT` variable with the default `linjialiang/wslctl`. For a fork, change the default to its exact `owner/repository` path. No second common variable is needed.
6. Select the x64 [cloud compiler](https://help.gitee.com/gitee-go/plugin/ci-build) with GCC 10.3. The script prepares [Rust and other tools](build-environment.md). The MSVC resource build supports older `llvm-rc` versions on Ubuntu 20.04 that lack `/no-preprocess`. Allow time for tests and cross-compilation and confirm that the ZIP check completes.

## Build resources and downloads

Both PR validation and release request **2C4G** for their `build@gcc` task. In each YAML file, the task's `strategy.resource` sets `cpu: "2"` and `memory: "4"`. Check the container header for `cpu: 2, memory: 4Gi` on the next run of each pipeline. A billable 2C4G job uses two core-minutes per minute. [Gitee Go resource settings and billing](https://help.gitee.com/enterprise/pipeline/billing/)

The [120-minute task limit](https://help.gitee.com/gitee-go/pipeline/advantage-options) includes downloads, compilation and tests. Gitee defaults to `CARGO_BUILD_JOBS=1` to reduce peak memory use. This controls Cargo parallelism only. During setup, `[gitee] Container quota` reports the visible cgroup limits and warns if either falls below the request. The build continues after a warning.

- For APT, Gitee Ubuntu workers and self-managed Debian workers prefer USTC whenever its probe succeeds. The worker ranks Tsinghua and Aliyun by speed and tries responsive mirrors first. If all probes fail, the order is USTC, Tsinghua, then Aliyun.
- The worker uses `apt-helper` to time parallel downloads of the current release's `InRelease` file from all three mirrors. If the helper is absent, curl requests the first 256 KiB of the amd64 `Packages.xz` index instead. Each probe has a 10-second limit.
- APT uses temporary sources for Ubuntu (`main`, `universe`) or Debian (`main`). Both retain archive signature checks, regular updates and security updates. Each mirror gets 180 seconds to update indexes and 420 seconds to download packages. Network failures and timeouts trigger a switch. Verification failures and package database locks stop the job. These limits exclude installation, which stops on failure.
- Toolchain downloads and dependency prefetches follow the [Gitee mirror order](build-environment.md#caches-and-mirrors). Cargo and pnpm then use the prefetched dependencies offline.
- PR validation and release jobs verify the [fnm archive](build-environment.md#fnm-archive) and Oh My Zsh snapshot offline from the checkout by default. Leave `WSLCTL_FNM_CACHE` and `WSLCTL_FNM_URL` unset to use this fnm copy. Both jobs still need network access to prepare other dependencies.

If all mirrors remain slow, preinstall dependencies on disposable Linux x64 workers in a Gitee Go host group. Select `shell@agent`, bind the group and check out the event commit. Preserve the pipeline parameters. Run `bash scripts/ci/build/pipeline.sh validate gitee` for PRs or `bash scripts/ci/build/pipeline.sh release gitee` for trusted pushes to `main`. Use separate workers for the two jobs. Both still run the setup script. [Host groups and commands](https://help.gitee.com/gitee-go/plugin/shell)

## Publish and verify

If Gitee is missing `v0.1.0-rc.2`, [recover it first](#recover-historical-prereleases). For a new version, push the [reviewed commit](release.md) to `main`. Open **wslctl Windows release** in Gitee Go and follow the `[gitee/release]` lines.

1. The job checks for both variables, prepares the Linux toolchain and verifies the checkout. The full `GITEE_COMMIT` must match `HEAD`, and `origin` must match the configured Gitee repository even when `GITEE_REPO` is a display name. The publisher rejects PRs because `GITEE_BRANCH` and `GITEE_COMMIT` can describe their target.
2. Tests, Windows cross-compilation and ZIP checks must pass before the job reaches `Publish Windows release`.
3. For a new version the publisher verifies the remote `main` commit. It sends JSON to [OpenAPI v5](https://gitee.com/api/v5/swagger_doc/repos) to create the tag and release, using the full commit SHA in `refs` and `target_commitish`. If the new tag takes time to appear, the publisher retries the lookup only. It must confirm the SHA before creating the release.
4. The publisher uploads each attachment to `attach_files` as `multipart/form-data`, then downloads and checks the files. Look for `Verified 4 downloads` and confirm both EXEs, the ZIP and `SHA256SUMS` in **Releases / 发行版**. A rerun skips a complete, verified release. See [attachment limits](https://help.gitee.com/repository/release/create) and [troubleshooting](troubleshooting.md).

## Recover historical prereleases

Gitee's `main` has advanced past both release commits. If `v0.1.0-rc.2` is missing, pause the release trigger before syncing or rerunning the pipeline. Recover the original tag and files before resuming publication. Never tag the latest commit with a historical version.

| GitHub release | Original commit | Local directory |
| --- | --- | --- |
| [v0.1.0-rc.1](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.1) | `0a78d778f41d5fbd9e4f3fe43d40086227698989` | `dist/gitee-rc1/` |
| [v0.1.0-rc.2](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.2) | `6a85152e7f97bed9009de07435b880b6e705a3e1` | `dist/gitee-rc2/` |

1. Check that the GitHub tag and the release notes' `Source` line match the original commit in the table. Verify that this exact commit exists on Gitee. Stop on any mismatch.
2. Save both original EXEs, the Windows x64 ZIP and `SHA256SUMS` from that GitHub release in the indicated directory. Run the checks from the repository root with `rc=2` or `rc=1`. Verify the version and commit in `BUILD.txt` before continuing.

~~~sh
(
  set -e
  rc=2
  case "$rc" in
    1) manifest=fb59036e369e7b5ba76d49b3944a5c9579d8094616a05c679c5efb0159f48234 ;;
    2) manifest=38f9934df8b40c494605516bf4a1ccea76592f44ec04cf543f2ef896f8757033 ;;
    *) exit 1 ;;
  esac
  cd "dist/gitee-rc$rc"
  echo "$manifest  SHA256SUMS" | sha256sum -c -
  sha256sum -c SHA256SUMS
  unzip -tq "wslctl-0.1.0-rc.$rc-windows-x64.zip"
  unzip -p "wslctl-0.1.0-rc.$rc-windows-x64.zip" BUILD.txt
)
~~~

3. After approval, inspect Gitee's [tags](https://gitee.com/linjialiang/wslctl/tags) and [releases](https://gitee.com/linjialiang/wslctl/releases). Create the tag at the original SHA only if missing and verify the resulting commit. Stop and preserve existing data if the tag, release notes or bytes of any same-named file conflict.
4. If the release is missing, [create a prerelease](https://help.gitee.com/repository/release/create) for the verified tag. Preserve the original `Source` line and full checksum manifest. Upload only missing files, with `SHA256SUMS` last. Download all four to an empty directory, repeat the checks and verify the tag still points to the original commit.
