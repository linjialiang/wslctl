# Gitee Go

Use the Gitee repository's **Gitee Go** service and its managed `build@gcc` Linux environment. Gitee Go loads the project files in `.workflow/`. Publishing uses Gitee OpenAPI v5.

## First setup

1. In the target repository, open **Gitee Go / 流水线** and activate it. If prompted, complete the account verification and check the organization's build-minute balance. Select the existing or custom configuration. Creating pipelines from a template can add a commit. [Activation guide](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. Protect `main` and enable both reviewed files in the pipeline editor. Set `.workflow/validate.yml` to PRs targeting `main` only. Set `.workflow/release.yml` to pushes matching `main` exactly. Remove the old tag filter and disable any duplicate tag pipeline. [Trigger settings](https://help.gitee.com/gitee-go/pipeline/trigger)
3. Create a credential for a maintainer with access to this project, permission to create `v*` tags and releases, and the `projects` scope. Set `WSLCTL_GITEE_REPO` to the exact owner and repository path (for example, `linjialiang/wslctl`). Store `WSLCTL_GITEE_TOKEN` as a private variable. Only the release pipeline should reference these through `ref_variable`. Restrict edits, manual runs and use of private variables to trusted maintainers. Never expose release credentials to PRs. [Pipeline parameters](https://help.gitee.com/gitee-go/pipeline/parameter)
4. Select the x64 [cloud compiler](https://help.gitee.com/gitee-go/plugin/ci-build) with GCC 10.3. The script prepares [Rust and other tools](build-environment.md). The MSVC resource build supports older `llvm-rc` versions on Ubuntu 20.04 that lack `/no-preprocess`. Allow time for tests and cross-compilation and confirm that the ZIP check completes.

For an isolated self-managed worker, add a disposable Linux x64 host to a Gitee Go host group. Select `shell@agent`, bind the group and check out the event commit. Preserve the pipeline parameters. Run `bash scripts/ci/build/pipeline.sh validate gitee` for PRs or `bash scripts/ci/build/pipeline.sh release gitee` for trusted pushes to `main`. [Host groups and commands](https://help.gitee.com/gitee-go/plugin/shell)

## Publish and verify

Push the [reviewed commit](release.md) to `main`. The release preflight checks the private variable and repository identity. If `GITEE_REPO` contains a display name, the checkout's `origin` must identify the same Gitee owner and repository as `WSLCTL_GITEE_REPO`. Keep credentials and raw remote URLs out of logs. A PR may report its target in `GITEE_BRANCH` and `GITEE_COMMIT`, so the script also checks for PR parameters.

For a new version, the script creates a tag at the commit, reads it back, creates the Release, and uploads and verifies the files using `attach_files`. Confirm the four downloads in **Releases / 发行版**. Monitor the repository's [attachment limits](https://help.gitee.com/repository/release/create). See [OpenAPI v5](https://gitee.com/api/v5/swagger) and [troubleshooting](troubleshooting.md).
