# GitHub Actions

Use a repository administrator account to enable workflows. The supplied jobs select GitHub-hosted Ubuntu 24.04 x64 runners.

## Enable and check

1. In **Settings → Actions → General**, allow GitHub's own `actions/checkout`, `actions/setup-node`, `actions/upload-artifact` and `actions/download-artifact`. The workflow files pin their revisions. Allow job-level `contents: write` for the release job under the organization's token policy. [Actions settings](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/enabling-features-for-your-repository/managing-github-actions-settings-for-a-repository)
2. Push the reviewed `main` branch. In **Actions → Validate Windows build**, inspect `.github/workflows/validate.yml`. Open the run, select **validate** and check the toolchain, tests, docs and Windows packaging log. **Run workflow** on `main` repeats this check.
3. The worker runs [Linux setup](build-environment.md) automatically. Inspect available minutes and disk use if the queue stalls. For dedicated capacity, use **Settings → Actions → Runners → New self-hosted runner**. Register an isolated disposable Linux x64 runner with the displayed instructions and change `runs-on` to its labels. Include `gh` and unzip in a custom publish runner. [Runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## Release

1. Push an approved [version tag](release.md). The **Windows release** workflow in `.github/workflows/release.yml` checks out that tag with read access, tests and builds, then retains a `windows-x64` workflow artifact for seven days.
2. Only **publish** receives `GITHUB_TOKEN` as `GH_TOKEN` with write access. The job uses `gh release create --verify-tag --draft`, checks every upload by downloading it, then publishes the draft. [GitHub CLI release creation](https://cli.github.com/manual/gh_release_create)
3. Open **Releases**, verify the tag and download the four assets. If publishing fails, select **Re-run failed jobs** within the retention window to reuse the same build. Check [failure handling](troubleshooting.md) before retrying a conflict.
