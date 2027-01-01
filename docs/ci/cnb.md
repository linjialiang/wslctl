# CNB Cloud Native Build

CNB loads `.cnb.yml` from the event's source revision. The supplied jobs use a hosted Linux x64 worker and the `ubuntu:24.04` image.

## First setup

1. In the target organization, open **Organization settings → Cloud Native Build**. Allow builds for this repository and check available CPU and build quota. Protect `main` and let the trusted release identity create version tags and releases. [Build event rules](https://docs.cnb.cool/zh/build/trigger-rule.html)
2. Push the reviewed `main` branch including `.cnb.yml`. In the repository's build history open the `push` record. Check the worker architecture, image pull, [tool setup](build-environment.md), Rust tests, document build and release file check. Pull requests targeting `main` use the same check.
3. For dedicated capacity, an organization administrator can open **Organization settings → Build nodes → Add Runner**. Give the node a unique tag, follow **Connection instructions** on an isolated Linux x64 worker and verify it is online. Select that runner with `runner.namespace` and `runner.tags`. Custom nodes can run directly on the host, so allocate a disposable machine. [CNB build nodes](https://docs.cnb.cool/zh/build/build-node.html)
4. Use the temporary `CNB_TOKEN` of the trusted `main` push. The build script removes both this variable and its `TWINE_PASSWORD` alias before compiling. Confirm it can read the repository code (`repo-code:r` or higher) and write releases (`repo-release:rw`). CNB supplies `CNB_REPO_SLUG`, `CNB_BRANCH` and `CNB_COMMIT`. [Environment and access](https://docs.cnb.cool/zh/build/build-in-env.html)

## Publish and verify

Push the [approved commit](release.md) to `main`. Check `CNB_EVENT=push`, `CNB_BRANCH=main` and the full `CNB_COMMIT`. The same run creates and verifies the version tag and publishes the Release. Remove any separate `tag_push` job.

The publisher sends `Accept: application/vnd.cnb.api+json` to the [CNB API](https://api.cnb.cool/swagger.json), including the initial download request. JSON request bodies use `Content-Type: application/json`. For each missing file the script requests a signed upload URL with `overwrite=false` and `ttl=0` for permanent storage, uploads the bytes and confirms the upload with CNB. Signed uploads and download redirects receive no CNB credentials.

The script downloads and compares all five files. Check the release page and keep signed URLs out of [diagnostic reports](troubleshooting.md).
