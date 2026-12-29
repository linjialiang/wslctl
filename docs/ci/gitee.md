# Gitee Go

Use the Gitee repository's **Gitee Go** service and its managed `build@gcc` Linux environment. Gitee Go loads the project files in `.workflow/`. Publishing uses Gitee OpenAPI v5.

## First setup

1. In the target repository, open **Gitee Go / 流水线** and activate it. If prompted, complete the account verification and check the organization's build-minute balance. Select the existing or custom configuration. Creating pipelines from a template can add a commit. [Activation guide](https://help.gitee.com/gitee-go/get-started-in-3-steps)
2. Enable `.workflow/validate.yml` and `.workflow/release.yml` from the reviewed default branch. Check each in the editor. The first listens for pushes and PRs targeting `main`, the second for tag pushes with prefix `v`. Confirm that the release trigger has no branch filter. [Trigger settings](https://help.gitee.com/gitee-go/pipeline/trigger)
3. Create a release operator credential with repository access and the `projects` scope in the operator's personal access-token settings. In the repository's pipeline variables, set `WSLCTL_GITEE_REPO` to the exact namespace and project path such as `team/wslctl`. Store the credential as the private variable `WSLCTL_GITEE_TOKEN`. Reference both through `ref_variable` in the release pipeline only. Restrict who can edit the pipeline, push tags or start it with private variables. [Pipeline parameters](https://help.gitee.com/gitee-go/pipeline/parameter)
4. Select the x64 cloud compile task with GCC 10.3. The script bootstraps [Rust and other tools](build-environment.md). Allow the full test and cross-build duration. In the run history, open the validation step and confirm that the ZIP check completes. [Cloud compiler](https://help.gitee.com/gitee-go/plugin/ci-build)

For an isolated self-managed worker, add a disposable Linux x64 host to a Gitee Go host group. In a custom task select `shell@agent`, bind the group and arrange a fresh checkout of the triggering commit. Preserve the pipeline parameters. From the checkout root run `bash scripts/ci/build/pipeline.sh validate gitee` or, for an approved tag, `bash scripts/ci/build/pipeline.sh release gitee`. [Host groups and commands](https://help.gitee.com/gitee-go/plugin/shell)

## Publish and verify

Push the approved [release tag](release.md). Check `GITEE_COMMIT` against the checkout. The script compares the candidate version with the repository's tag list before opening or creating a Release. It uploads files with `attach_files` and re-downloads them. Inspect **Releases / 发行版** in the target repository. An HTTP 403 requires a check of the release operator's rights, token scope and attachment limits. See [OpenAPI v5](https://gitee.com/api/v5/swagger) and [troubleshooting](troubleshooting.md).
