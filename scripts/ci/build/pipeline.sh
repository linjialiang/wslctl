#!/usr/bin/env bash
# Entry point for ephemeral cloud workers. Never pass a release token to the build.
set -euo pipefail
set +x
mode=${1:?select validate or release}
platform=${2:?select github, gitee or cnb}
gitee_secret=${WSLCTL_GITEE_TOKEN:-}
cnb_secret=${CNB_TOKEN:-}
unset WSLCTL_GITEE_TOKEN CNB_TOKEN

source scripts/ci/setup/linux.sh
if [[ "$mode" == validate ]]; then
    bash scripts/ci/build/validate.sh
    node scripts/ci/package/bundle.mjs --local
    exit
fi
[[ "$mode" == release ]]

case "$platform" in
    github)
        [[ "$GITHUB_SERVER_URL" == https://github.com && "$GITHUB_REF_TYPE" == tag ]]
        export WSLCTL_TAG="$GITHUB_REF_NAME" WSLCTL_COMMIT="$GITHUB_SHA"
        ;;
    gitee)
        # Gitee Go does not always provide the tag in GITEE_BRANCH.
        # Recheck the actual tag and commit through the API before writing anything.
        tag="${GITEE_TAG:-${GITEE_BRANCH:-}}"
        if [[ -z "$tag" ]]; then
            tag="$(node --input-type=module -e 'import {metadata} from "./scripts/ci/package/files.mjs"; console.log(metadata(true).tag)')"
        fi
        export WSLCTL_TAG="${tag#refs/tags/}" WSLCTL_COMMIT="${GITEE_COMMIT:?Missing tag commit}"
        ;;
    cnb)
        [[ "$CNB_EVENT" == tag_push ]]
        export WSLCTL_TAG="$CNB_BRANCH" WSLCTL_COMMIT="${CNB_COMMIT:?Missing tag commit}"
        ;;
    *) exit 2 ;;
esac
node --input-type=module -e 'import {metadata} from "./scripts/ci/package/files.mjs"; metadata(false)'
bash scripts/ci/build/validate.sh
node scripts/ci/package/bundle.mjs

case "$platform" in
    github) echo "The GitHub publish job will use this build's artifacts." ;;
    gitee) WSLCTL_GITEE_TOKEN="$gitee_secret" node scripts/ci/publish/release.mjs gitee ;;
    cnb) CNB_TOKEN="$cnb_secret" node scripts/ci/publish/release.mjs cnb ;;
esac
