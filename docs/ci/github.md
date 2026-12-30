# GitHub Actions

Use a repository administrator account to enable workflows. The supplied jobs select GitHub-hosted Ubuntu 24.04 x64 runners.

## Enable and check

1. In **Settings → Actions → General**, allow GitHub's own `actions/checkout`, `actions/setup-node`, `actions/upload-artifact` and `actions/download-artifact`. The workflow files pin their revisions. Allow job-level `contents: write` for the release job under the organization's token policy. [Actions settings](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)
2. Protect `main` with an active branch protection rule or ruleset before the first push. Require review of changes and permit the release job to create `v*` tags. The workflow checks [`github.ref_protected`](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#github-context). Without protection, it retains the build for inspection and stops before publication.
3. The worker runs [Linux setup](build-environment.md) automatically. Inspect available minutes and disk use if the queue stalls. For dedicated capacity, use **Settings → Actions → Runners → New self-hosted runner**. Register an isolated disposable Linux x64 runner with the displayed instructions and change `runs-on` to its labels. Include `gh` and unzip in a custom publish runner. [Runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## Release

1. The current ruleset requires a pull request to merge the approved [version](release.md) into `main`. **Validate Windows build** checks PRs and manual runs only. After merging, open **Actions → Windows release**. **Check main branch protection** (`protection`) and **build** run in parallel. A successful read-only build saves the four files as `windows-x64` for seven days even if the protection check fails.
2. **publish** requires both jobs to pass and `main` to be protected. Only this job receives a writable `GITHUB_TOKEN`. It creates the tag with the Git references API, creates a draft with `gh release create --verify-tag --draft`, uploads the files, verifies each download and publishes the draft. The same workflow handles tagging and publication because a [token-generated push](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow) does not start another push workflow.
3. Open **Releases**, verify the tag and download the four assets. If publishing fails, select **Re-run failed jobs** within the retention window to reuse the same build. Check [failure handling](troubleshooting.md) before retrying a conflict.
