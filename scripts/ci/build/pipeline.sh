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

ci_stage=
finish_stage() {
    if [[ $platform == gitee && -n $ci_stage ]]; then
        printf '[%s/%s] %s elapsed %ds\n' "$platform" "$mode" "$ci_stage" "$((SECONDS - stage_started))" >&2
    fi
}
begin_stage() {
    finish_stage
    ci_stage=$1
    stage_started=$SECONDS
    printf '[%s/%s] %s\n' "$platform" "$mode" "$ci_stage" >&2
}
report_failure() {
    local status=$?
    finish_stage
    if (( status != 0 )); then
        printf '[%s/%s] %s failed (exit %d)\n' "$platform" "$mode" "$ci_stage" "$status" >&2
    fi
}
trap report_failure EXIT

if [[ "$mode" == release && "$platform" != github ]]; then
    begin_stage "Check release credentials"
    if [[ "$platform" == gitee ]]; then
        [[ -n "$gitee_secret" ]] || { echo "Missing WSLCTL_GITEE_TOKEN. Check the encrypted common variable and ref_variable in Gitee Go." >&2; exit 1; }
        case "$gitee_secret" in
            *[[:space:]]*|'$WSLCTL_GITEE_TOKEN'|'${WSLCTL_GITEE_TOKEN}')
                echo "Invalid WSLCTL_GITEE_TOKEN. Supply the raw token without whitespace or a variable reference." >&2
                exit 1 ;;
        esac
        [[ -n "${WSLCTL_GITEE_REPO:-}" ]] || { echo "Missing WSLCTL_GITEE_REPO. Check variables.WSLCTL_GITEE_REPO.default in .workflow/release.yml." >&2; exit 1; }
    else
        [[ -n "$cnb_secret" ]] || { echo "Missing CNB_TOKEN" >&2; exit 1; }
    fi
fi

begin_stage "Prepare Linux toolchain"
source scripts/ci/setup/linux.sh
if [[ "$mode" == release ]]; then
    begin_stage "Check push, repository and checkout"
    node scripts/ci/package/files.mjs "$platform"
fi
begin_stage "Validate and cross-compile"
WSLCTL_CI_PLATFORM="$platform" bash scripts/ci/build/validate.sh
begin_stage "Package and verify Windows files"
if [[ "$mode" == validate ]]; then
    node scripts/ci/package/bundle.mjs --local
    exit
fi

node scripts/ci/package/bundle.mjs "$platform"
if [[ "$platform" == github ]]; then
    echo "The GitHub publish job will use this build's artifacts."
    exit
fi
begin_stage "Publish Windows release"
case "$platform" in
    gitee) WSLCTL_GITEE_TOKEN="$gitee_secret" node scripts/ci/publish/release.mjs gitee ;;
    cnb) CNB_TOKEN="$cnb_secret" node scripts/ci/publish/release.mjs cnb ;;
esac
