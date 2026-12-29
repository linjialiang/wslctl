#!/usr/bin/env bash
# Only the publisher receives the release token. GitHub publishes in a separate job.
set -euo pipefail
set +ax
mode=${1:?select validate or release}
platform=${2:?select github, gitee or cnb}
case "$mode" in validate|release) ;; *) exit 2 ;; esac
case "$platform" in github|gitee|cnb) ;; *) exit 2 ;; esac

# CNB also exposes the job token as TWINE_PASSWORD.
unset gitee_secret cnb_secret
gitee_secret=${WSLCTL_GITEE_TOKEN:-}
cnb_secret=${CNB_TOKEN:-}
unset WSLCTL_GITEE_TOKEN CNB_TOKEN TWINE_PASSWORD GH_TOKEN GITHUB_TOKEN

source scripts/ci/setup/linux.sh
bash scripts/ci/build/validate.sh
if [[ "$mode" == validate ]]; then
    node scripts/ci/package/bundle.mjs --local
    exit
fi

node scripts/ci/package/bundle.mjs "$platform"
case "$platform" in
    github) echo "The GitHub publish job will use this build's artifacts." ;;
    gitee) WSLCTL_GITEE_TOKEN="$gitee_secret" node scripts/ci/publish/release.mjs gitee ;;
    cnb) CNB_TOKEN="$cnb_secret" node scripts/ci/publish/release.mjs cnb ;;
esac
