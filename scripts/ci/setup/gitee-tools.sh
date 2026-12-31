#!/usr/bin/env bash
# Sourced by linux.sh on Gitee only. Never echo server URLs or signed redirects.

# Read the container limits before installing packages. Host CPU and RAM totals
# can exceed the allocation. An unavailable controller must not block the build.
gitee_report_limits() {
    LC_ALL=C awk -v root="$1" '
        function limit(file, value) {
            file = root "/" file
            if ((getline value < file) != 1) value = ""
            close(file)
            return value
        }
        BEGIN {
            CONVFMT = "%.10g"
            cpu = memory = "unknown"
            spec = limit("cpu.max")
            if (spec == "") {
                quota = limit("cpu/cpu.cfs_quota_us")
                period = limit("cpu/cpu.cfs_period_us")
                if (quota == "") {
                    quota = limit("cpu,cpuacct/cpu.cfs_quota_us")
                    period = limit("cpu,cpuacct/cpu.cfs_period_us")
                }
            } else if (split(spec, fields) == 2) {
                quota = fields[1]
                period = fields[2]
            }
            if (quota == "max" || quota == "-1") cpu = "unlimited"
            else if (quota ~ /^[1-9][0-9]*$/ && period ~ /^[1-9][0-9]*$/) {
                cpu = quota / period
                if (cpu < 2) low = 1
            }

            bytes = limit("memory.max")
            if (bytes == "") bytes = limit("memory/memory.limit_in_bytes")
            if (bytes == "max" || bytes == "-1") memory = "unlimited"
            else if (bytes ~ /^[0-9]+$/) {
                # The cgroup v1 default on x86-64 is LONG_MAX rounded down to a page.
                memory = bytes >= 9223372036854771712 ? "unlimited" : (bytes / 1073741824) "Gi"
                if (bytes < 4294967296) low = 1
            }
            print "[gitee] Container quota: cpu: " cpu ", memory: " memory
            if (low) print "[gitee] WARNING: Below 2C4G. Check build@gcc strategy.resource and the Gitee task configuration."
        }
    ' >&2 || echo "[gitee] Container quotas unavailable" >&2
}

gitee_registry_fetch() {
    local limit=$1 label=$2 log status=0 started=$SECONDS
    shift 2
    log=$(mktemp "$tools_dir/registry.XXXXXXXX") || return 1
    echo "[gitee] $label (limit ${limit}s)" >&2
    if timeout --kill-after=10s "${limit}s" "$@" >"$log" 2>&1; then
        echo "[gitee] $label completed in $((SECONDS - started))s" >&2
    else
        status=$?
        echo "[gitee] $label failed after $((SECONDS - started))s (exit $status)" >&2
        # Only an unavailable source warrants a retry. Do not mask verification failures.
        if grep -Eqi 'checksum|integrity|hash mismatch|invalid signature|signature verification|certificate|invalid peer' "$log"; then
            echo "[gitee] Integrity or TLS verification failed. Check the trusted source." >&2
            status=1
        elif grep -Eqi 'lock ?file.*needs to be updated|ERR_PNPM_.*LOCKFILE' "$log"; then
            echo "[gitee] Check the workspace lockfile." >&2
            status=1
        elif [[ $status == 124 ]] || grep -Eqi 'timed? ?out|network|connect|dns|resolve host|failed to download|could not download|successful http|http status|unexpected eof|ERR_PNPM_.*FETCH|ENOTFOUND|ECONN|EAI_AGAIN' "$log"; then
            echo "[gitee] Download timed out or source unavailable." >&2
            status=75
        else
            echo "[gitee] Check tool versions, local configuration and disk space." >&2
            status=1
        fi
    fi
    rm -f -- "$log"
    return "$status"
}

gitee_toolchain_install() {
    local channel=$1 site
    local -a sites=(rsproxy tencent official)
    if [[ -n ${RUSTUP_DIST_SERVER:-} ]]; then sites=(configured); fi
    # Rustup fetches the compiler, tools and three cross targets in one invocation.
    for site in "${sites[@]}"; do
        case $site in
            rsproxy) export RUSTUP_DIST_SERVER=https://rsproxy.cn ;;
            tencent) export RUSTUP_DIST_SERVER=https://mirrors.cloud.tencent.com/rustup ;;
            official) export RUSTUP_DIST_SERVER=https://static.rust-lang.org ;;
        esac
        gitee_registry_fetch 600 "Rust $channel ($site)" "${rust_install[@]}" && return 0
        [[ $? == 75 ]] || return 1
    done
    return 1
}

gitee_cargo_fetch() {
    local existing=${CARGO_HOME:-$HOME/.cargo} config home_config mirror_home site index
    local -a fetch=(cargo fetch --locked --target x86_64-unknown-linux-gnu --target x86_64-unknown-linux-musl
        --target x86_64-pc-windows-gnu --target x86_64-pc-windows-msvc)
    # An unrelated build or linker setting should not bypass the mirrors.
    local configured=${CARGO_NET_OFFLINE:-false}
    for config in "$existing/config" "$existing/config.toml" .cargo/config .cargo/config.toml; do
        [[ -f "$config" ]] || continue
        if grep -Eq '^[[:space:]]*(\[[[:space:]]*(source|registries|registry)\b|source\.|(net\.)?offline[[:space:]]*=[[:space:]]*true\b)' "$config"; then
            configured=true
        fi
    done
    if [[ $configured == true ]]; then
        gitee_registry_fetch 300 "Cargo (configured)" "${fetch[@]}" || return 1
        return 0
    fi
    home_config="$existing/config.toml"
    if [[ -f "$existing/config" ]]; then home_config="$existing/config"; fi
    for site in rsproxy ustc; do
        case $site in
            rsproxy) index=https://rsproxy.cn/index/ ;;
            ustc) index=https://mirrors.ustc.edu.cn/crates.io-index/ ;;
        esac
        # Isolate the registry cache and keep rustup's original bin directory on PATH.
        mirror_home=$(mktemp -d "$tools_dir/cargo.XXXXXXXX") || return 1
        if [[ -f "$home_config" ]]; then
            cat "$home_config" >"$mirror_home/config.toml" || return 1
        fi
        printf '\n[source.crates-io]\nreplace-with = "%s"\n[source.%s]\nregistry = "sparse+%s"\n' \
            "$site" "$site" "$index" >>"$mirror_home/config.toml" || return 1
        if CARGO_HOME="$mirror_home" gitee_registry_fetch 300 "Cargo ($site)" "${fetch[@]}"; then
            export CARGO_HOME="$mirror_home"
            return 0
        else
            [[ $? == 75 ]] || return 1
        fi
    done
    gitee_registry_fetch 300 "Cargo (crates.io)" "${fetch[@]}" || return 1
}

gitee_rust_setup() {
    gitee_toolchain_install "$1" || return 1
    gitee_cargo_fetch || return 1
    export CARGO_NET_OFFLINE=true
}

# Archive hashes are independent of the download site. A private override is
# authoritative and its URL must not appear in CI output.
gitee_archive() {
    local name=$1 file=$2 digest=$3 path=$4 upstream=$5 mirror=$6 custom=$7 backup=$8
    local source root metrics status label
    local -a sources=(mirror backup upstream)
    if [[ -n $custom ]]; then
        [[ $custom == https://* && $custom != *[@?#[:space:]]* ]] || {
            echo "[gitee] Expected an HTTPS download root without credentials, query or fragment" >&2
            return 1
        }
        sources=(custom)
    fi
    for source in "${sources[@]}"; do
        root=${!source}
        label=custom
        if [[ $source != custom ]]; then
            label=${root#https://}
            label=${label%%/*}
        fi
        echo "[gitee] $name ($label)" >&2
        if metrics=$(curl -q --proto '=https' --proto-redir '=https' --fail --silent --location \
            --connect-timeout 10 --max-time 180 --speed-limit 32768 --speed-time 20 \
            --write-out '%{http_code} %{speed_download} B/s %{time_total}s' \
            --output "$file" "${root%/}/$path"); then
            echo "[gitee] $name HTTP $metrics" >&2
            printf '%s  %s\n' "$digest" "$file" | sha256sum -c - || return 1
            return 0
        else
            status=$?
            echo "[gitee] $name download failed (curl $status, HTTP $metrics)" >&2
            case "$status" in 5|6|7|16|18|22|28|47|52|55|56|92) ;; *) return 1 ;; esac
        fi
    done
    return 1
}

gitee_pnpm_setup() {
    local mirror=https://registry.npmmirror.com backup=https://mirrors.cloud.tencent.com/npm/ upstream=https://registry.npmjs.org
    local archive="$tools_dir/pnpm.tgz" custom=${npm_config_registry:-${NPM_CONFIG_REGISTRY:-}} site
    local -a sites=(npmmirror tencent npm)
    if [[ -n $custom ]]; then sites=(configured); fi
    # Set the registry before invoking either package manager. Never write a global .npmrc.
    unset NPM_CONFIG_REGISTRY
    export npm_config_registry=${custom:-$mirror} npm_config_update_notifier=false NO_UPDATE_NOTIFIER=1
    export npm_config_audit=false npm_config_fund=false COREPACK_ENABLE_NETWORK=0
    # Verify the bootstrap package before npm can run any downloaded code.
    [[ $1 == pnpm@10.33.0 ]] || { echo "Update the pinned Gitee pnpm checksum" >&2; return 1; }
    gitee_archive pnpm "$archive" bfcc1bcbad279b13a516c446a75b3c58b6904b45d57a1951411015e50b751a80 \
        "pnpm/-/pnpm-${1#*@}.tgz" "$upstream" "$mirror" "$custom" "$backup" || return 1
    npm install --prefix "$tools_dir" --global --offline --ignore-scripts --no-audit --no-fund "$archive" || return 1
    export npm_config_manage_package_manager_versions=false
    local -a fetch=(pnpm fetch --frozen-lockfile --ignore-scripts)
    for site in "${sites[@]}"; do
        case $site in
            tencent) export npm_config_registry=$backup ;;
            npm) export npm_config_registry=$upstream ;;
        esac
        if gitee_registry_fetch 300 "Docs ($site)" "${fetch[@]}"; then
            export npm_config_offline=true
            return 0
        else
            [[ $? == 75 ]] || return 1
        fi
    done
    return 1
}
