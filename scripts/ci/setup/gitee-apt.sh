#!/usr/bin/env bash
# Sourced only on disposable Debian and Ubuntu runners. The probe never supplies packages.
gitee_apt_probe() {
    local host=$1 os=$2 suite=$3 file=$4 start elapsed sample status bytes speed
    # APT and curl can receive very different throughput on the same worker.
    # Time APT's own transport when available. Never reuse the probe as metadata.
    if command -v apt-helper >/dev/null; then
        start=$(date +%s%3N)
        if timeout --kill-after=2s 10s apt-helper -o Acquire::Retries=0 -o Acquire::https::AllowRedirect=false \
            download-file "https://$host/$os/dists/$suite/InRelease" "$file" >/dev/null 2>&1; then
            elapsed=$(( $(date +%s%3N) - start ))
            if (( elapsed > 0 )) && grep -qx "Codename: $suite" "$file" &&
                grep -qx -- '-----END PGP SIGNATURE-----' "$file"; then
                bytes=$(stat -c %s "$file")
                echo "$((bytes * 1000 / elapsed)) $host"
                return
            fi
        fi
    elif command -v curl >/dev/null && sample=$(curl -q --silent --fail --location \
        --proto '=https' --proto-redir '=https' --connect-timeout 4 --max-time 10 \
        --range 0-262143 --output /dev/null --write-out '%{http_code} %{size_download} %{speed_download}' \
        "https://$host/$os/dists/$suite/main/binary-amd64/Packages.xz"); then
        read -r status bytes speed <<< "$sample"
        speed=${speed%%.*}
        bytes=${bytes%%.*}
        if [[ $speed =~ ^[0-9]+$ && $bytes =~ ^[0-9]+$ ]] &&
            { [[ $status == 206 && $bytes == 262144 ]] || [[ $status == 200 && $bytes -ge 262144 ]]; }; then
            echo "$speed $host"
            return
        fi
    fi
    # Keep unmeasured mirrors available as a last resort.
    echo "0 $host"
}

# Only a failed download can be retried. APT also uses exit 100 for a
# verification failure or a blocked package database, so inspect the diagnostic.
gitee_apt_fetch() {
    local host=$1 stage=$2 limit=$3 log=$4 start=$SECONDS status
    shift 4
    echo "[gitee/apt] $host $stage (${limit}s limit)" >&2
    if "${admin[@]}" env LC_ALL=C timeout --kill-after=10s "${limit}s" "$@" </dev/null 2>&1 | tee "$log"; then
        echo "[gitee/apt] $host $stage completed in $((SECONDS - start))s" >&2
        return 0
    else
        status=$?
    fi
    echo "[gitee/apt] $host $stage failed (exit $status, $((SECONDS - start))s)" >&2
    if grep -Eqi 'GPG error|signature|not signed|NO_PUBKEY|missing key|sqv returned an error|Hash Sum mismatch|unexpected size|certificate|cannot be authenticated|unauthenticated|could not get lock|unable to (acquire .*lock|lock)|dpkg was interrupted' "$log"; then
        echo "[gitee/apt] Check package verification and database locks before retrying" >&2
        return 1
    fi
    case "$status" in 100|124|137) return 75 ;; *) return 1 ;; esac
}

gitee_apt_install() (
    set -euo pipefail
    local os=$1 suite=$2 tmp host speed components security
    shift 2
    case "$os" in
        ubuntu) components="main universe"; security=ubuntu ;;
        debian) components=main; security=debian-security ;;
        *) echo "Unsupported APT distribution" >&2; exit 1 ;;
    esac
    [[ $suite =~ ^[a-z][a-z0-9-]+$ ]] || { echo "Invalid APT suite" >&2; exit 1; }
    local entry="deb [arch=amd64 signed-by=/usr/share/keyrings/$os-archive-keyring.gpg]"
    local -a hosts=(mirrors.ustc.edu.cn mirrors.tuna.tsinghua.edu.cn mirrors.aliyun.com)
    local -a order=()
    tmp=$(mktemp -d /tmp/wslctl-apt.XXXXXXXX)
    trap '"${admin[@]}" rm -rf -- "$tmp"' EXIT
    (umask 077; : > "$tmp/apt.log")
    chmod 755 "$tmp"
    for host in "${hosts[@]}"; do
        gitee_apt_probe "$host" "$os" "$suite" "$tmp/probe-$host" > "$tmp/rank-$host" &
    done
    wait
    # Prefer USTC when reachable. Rank fallbacks by speed and keep the
    # configured order when no probe succeeds.
    sort -s -nr -k1,1 "${hosts[@]/#/$tmp/rank-}" > "$tmp/speeds"
    while read -r speed host; do
        echo "[gitee/apt] $host probe: $speed B/s (0 = unavailable)" >&2
        if [[ $host == "${hosts[0]}" && $speed != 0 ]]; then
            order=("$host" "${order[@]}")
        else
            order+=("$host")
        fi
    done < "$tmp/speeds"

    # Keep each mirror's signed indexes separate. Never edit /etc/apt or reuse
    # a failed update's metadata. APT verifies cached debs against the new index.
    mkdir -p "$tmp/archives/partial"
    for host in "${order[@]}"; do
        local lists="$tmp/lists-$host" sources="$tmp/$host.list"
        mkdir -p "$lists/partial"
        {
            echo "$entry https://$host/$os $suite $components"
            echo "$entry https://$host/$os $suite-updates $components"
            echo "$entry https://$host/$security $suite-security $components"
        } > "$sources"
        local -a apt=(apt-get -o "Dir::Etc::sourcelist=$sources" -o Dir::Etc::sourceparts=- \
            -o "Dir::State::lists=$lists" -o "Dir::Cache::archives=$tmp/archives" \
            -o Acquire::Languages=none -o Acquire::Retries=1 -o Acquire::https::Timeout=20 \
            -o APT::Update::Error-Mode=any)
        gitee_apt_fetch "$host" update 180 "$tmp/apt.log" "${apt[@]}" update || {
            [[ $? == 75 ]] || exit 1
            continue
        }
        gitee_apt_fetch "$host" download 420 "$tmp/apt.log" "${apt[@]}" --download-only install -y --no-install-recommends "$@" || {
            [[ $? == 75 ]] || exit 1
            continue
        }
        # Do not interrupt or retry dpkg.
        echo "[gitee/apt] $host installing verified packages" >&2
        "${admin[@]}" env DEBIAN_FRONTEND=noninteractive "${apt[@]}" --no-download install -y --no-install-recommends "$@" </dev/null || exit $?
        exit 0
    done
    echo "[gitee/apt] All $os mirrors failed before installation" >&2
    exit 1
)
