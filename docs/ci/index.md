# Pipeline overview

A runner is the machine that executes a workflow. A workflow selects the events, tools and commands. Each of the three public repositories builds Windows x64 binaries on its own Linux runner.

| Repository | Trigger and configuration | Destination |
| --- | --- | --- |
| Gitea | Source storage, Actions disabled | LAN source and tags |
| [GitHub](github.md) | GitHub Actions in `.github/workflows/` | GitHub Releases |
| [Gitee](gitee.md) | Gitee Go in `.workflow/` | Gitee Releases |
| [CNB](cnb.md) | Cloud Native Build in `.cnb.yml` | CNB Releases |

## Prepare the repositories

1. On the internal Gitea repository, select `main` as its default branch. In repository settings, open the repository features or units section, clear **Actions** and save. Check this before the first push. Gitea can discover `.github/workflows`. The GitHub jobs also check the hosting URL. [Gitea workflow configuration](https://docs.gitea.com/administration/config-cheat-sheet/)
2. Have the operator of the publishing computer configure the three public repositories independently. Set `main` as their default branch and restrict `v*` tag creation to release maintainers.
3. Send the reviewed source to each site. Complete the provider setup linked above and test a branch run. Each provider validates `main` updates and pull requests targeting `main`.
4. Send the same reviewed commit and [version tag](release.md) to each destination from the publishing computer. Only the receiving site runs its release workflow.

Each provider checks its own package. Take the ZIP and checksums from the same site. See [build environment](build-environment.md) and [troubleshooting](troubleshooting.md).
