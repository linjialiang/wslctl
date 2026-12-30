# Gitee Go

Use the Gitee repository's **Gitee Go** service and its managed `build@gcc` Linux environment. Gitee Go loads the project files in `.workflow/`. Publishing uses Gitee OpenAPI v5.

## First setup

1. In the target repository, open **Gitee Go / 流水线** and activate it. If prompted, complete the account verification and check the organization's build-minute balance. Select the existing or custom configuration. Creating pipelines from a template can add a commit. [Activation guide](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. Protect `main` and enable both reviewed files in the pipeline editor. Set `.workflow/validate.yml` to PRs targeting `main` only. Set `.workflow/release.yml` to pushes matching `main` exactly. Remove the old tag filter and disable any duplicate tag pipeline. [Trigger settings](https://help.gitee.com/gitee-go/pipeline/trigger)
3. Create a credential for a maintainer with access to this project, permission to create `v*` tags and releases, and the `projects` scope. Set `WSLCTL_GITEE_REPO` to the exact owner and repository path (for example, `linjialiang/wslctl`). Store the token alone in the private variable `WSLCTL_GITEE_TOKEN`. The publisher adds the `Bearer` prefix. Only the release pipeline should reference these through `ref_variable`. Restrict edits, manual runs and use of private variables to trusted maintainers. Never expose release credentials to PRs. [Pipeline parameters](https://help.gitee.com/gitee-go/pipeline/parameter)
4. Select the x64 [cloud compiler](https://help.gitee.com/gitee-go/plugin/ci-build) with GCC 10.3. The script prepares [Rust and other tools](build-environment.md). The MSVC resource build supports older `llvm-rc` versions on Ubuntu 20.04 that lack `/no-preprocess`. Allow time for tests and cross-compilation and confirm that the ZIP check completes.

For an isolated self-managed worker, add a disposable Linux x64 host to a Gitee Go host group. Select `shell@agent`, bind the group and check out the event commit. Preserve the pipeline parameters. Run `bash scripts/ci/build/pipeline.sh validate gitee` for PRs or `bash scripts/ci/build/pipeline.sh release gitee` for trusted pushes to `main`. [Host groups and commands](https://help.gitee.com/gitee-go/plugin/shell)

## Publish and verify

Push the [reviewed commit](release.md) to `main`. Open **wslctl Windows release** in Gitee Go and follow the `[gitee/release]` lines.

1. The job checks for both variables, prepares the Linux toolchain and verifies the checkout. The full `GITEE_COMMIT` must match `HEAD`, and `origin` must match the configured Gitee repository even when `GITEE_REPO` is a display name. The publisher rejects PRs because `GITEE_BRANCH` and `GITEE_COMMIT` can describe their target.
2. Tests, Windows cross-compilation and ZIP checks must pass before the job reaches `Publish Windows release`.
3. For a new version the publisher verifies the remote `main` commit. It sends JSON to [OpenAPI v5](https://gitee.com/api/v5/swagger_doc/repos) to create the tag and release, using the full commit SHA in `refs` and `target_commitish`. If the new tag takes time to appear, the publisher retries the lookup only. It must confirm the SHA before creating the release.
4. The publisher uploads each attachment to `attach_files` as `multipart/form-data`, then downloads and checks the files. Look for `Verified 4 downloads` and confirm both EXEs, the ZIP and `SHA256SUMS` in **Releases / 发行版**. A rerun skips a complete, verified release. See [attachment limits](https://help.gitee.com/repository/release/create) and [troubleshooting](troubleshooting.md).

## Recover v0.1.0-rc.1

Use this procedure only for the missing historical Gitee release. Later versions continue to publish automatically.

1. Before syncing the next version, check the [original GitHub release](https://github.com/linjialiang/wslctl/releases/tag/v0.1.0-rc.1) and [Gitee main](https://gitee.com/api/v5/repos/linjialiang/wslctl/branches/main). The original tag, the release notes' `Source` line and the intended Gitee commit must all identify `0a78d778f41d5fbd9e4f3fe43d40086227698989`. If the branch has advanced, stop for review. Never tag a newer commit with the old version.
2. Save the two original EXEs, Windows x64 ZIP and `SHA256SUMS` from that GitHub release in a separate `dist/gitee-rc1/` directory. Run the following checks from the repository root. Confirm the version and commit in `BUILD.txt`. Stop on any mismatch.

~~~sh
(
  set -e
  cd dist/gitee-rc1
  echo 'fb59036e369e7b5ba76d49b3944a5c9579d8094616a05c679c5efb0159f48234  SHA256SUMS' | sha256sum -c -
  sha256sum -c SHA256SUMS
  unzip -tq wslctl-0.1.0-rc.1-windows-x64.zip
  unzip -p wslctl-0.1.0-rc.1-windows-x64.zip BUILD.txt
)
~~~

3. After approval, inspect Gitee's [tags](https://gitee.com/linjialiang/wslctl/tags) and [releases](https://gitee.com/linjialiang/wslctl/releases). Create the tag at the original SHA only if missing and verify the resulting commit. Stop and preserve existing data if the tag, release notes or bytes of any same-named file conflict.
4. If the release is missing, [create a prerelease](https://help.gitee.com/repository/release/create) for the verified tag. Preserve the original `Source` line and full checksum manifest. Upload only missing files, with `SHA256SUMS` last. Download all four to an empty directory, repeat the checks and verify the tag still points to the original commit.
