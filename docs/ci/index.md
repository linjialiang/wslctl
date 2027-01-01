# Pipeline overview

A runner is the machine that executes a workflow. A workflow selects the events, tools and commands. Each of the three public repositories builds Windows x64 binaries on its own Linux runner.

See how to [increment RC numbers automatically](release.md#increment-rc-numbers-automatically) and [publish a stable release](release.md#publish-a-stable-release). Both workflows produce downloadable EXEs.

| Repository | Trigger and configuration | Destination |
| --- | --- | --- |
| Gitea | Source storage, Actions disabled | LAN source and tags |
| [GitHub](github.md) | GitHub Actions in `.github/workflows/` | GitHub Releases |
| [Gitee](gitee.md) | Gitee Go in `.workflow/` | Gitee Releases |
| [CNB](cnb.md) | Cloud Native Build in `.cnb.yml` | CNB Releases |

## Prepare the repositories

1. On the internal Gitea repository, select `main` as its default branch. In repository settings, open the repository features or units section, clear **Actions** and save. Check this before the first push. Gitea can discover `.github/workflows`. The GitHub jobs also check the hosting URL. [Gitea workflow configuration](https://docs.gitea.com/administration/config-cheat-sheet/)
2. Set `main` as the default branch on each public host and protect it. Require review of workflow changes. Let only the release identity and authorized maintainers create `v*` tags. Prevent tag updates and deletions.
3. Follow the provider guides above before the first push. When migrating, remove any old tag triggers in the pipeline editor. Pull requests targeting `main` only validate the build.
4. Follow the [release steps](release.md) to sync the GitHub `main` commit after the PR merges. Each host publishes independently. A push to Gitea alone does not update the public copies.

Each provider checks its own package. Take the executables and checksums from the same site. See [build environment](build-environment.md) and [troubleshooting](troubleshooting.md).
