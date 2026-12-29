# CNB Cloud Native Build

CNB loads `.cnb.yml` from the event's source revision. The supplied jobs use a hosted Linux x64 worker and the `ubuntu:24.04` image.

## First setup

1. In the target organization, open **Organization settings → Cloud Native Build**. Allow builds for this repository and check available CPU and build quota. Give the maintainer rights to create protected version tags and releases. [Build event rules](https://docs.cnb.cool/zh/build/trigger-rule.html)
2. Push the reviewed `main` branch including `.cnb.yml`. In the repository's build history open the `push` record. Check the worker architecture, image pull, [tool setup](build-environment.md), Rust tests, document build and ZIP check. Pull requests targeting `main` use the same check.
3. For dedicated capacity, an organization administrator can open **Organization settings → Build nodes → Add Runner**. Give the node a unique tag, follow **Connection instructions** on an isolated Linux x64 worker and verify it is online. Select that runner with `runner.namespace` and `runner.tags`. Custom nodes can run directly on the host, so allocate a disposable machine. [CNB build nodes](https://docs.cnb.cool/zh/build/build-node.html)
4. Use the temporary `CNB_TOKEN` provided to the trusted tag job. Confirm it can read the repository code (`repo-code:r` or higher) and write releases (`repo-release:rw`). CNB supplies `CNB_REPO_SLUG`, `CNB_BRANCH` and `CNB_COMMIT`. [Environment and access](https://docs.cnb.cool/zh/build/build-in-env.html)

## Publish and verify

Push the approved [version tag](release.md). Open the `tag_push` record for `v*` and check the commit. The script verifies the tag, queries or creates the Release, then requests an upload URL for each missing attachment. It sets `overwrite` to false and `ttl` to zero for permanent storage. It uploads the bytes, confirms each upload and downloads the result for comparison. Check all four files on the release page. Keep private URLs out of logs and reports. [CNB OpenAPI](https://api.cnb.cool/swagger.json) · [Troubleshooting](troubleshooting.md)
