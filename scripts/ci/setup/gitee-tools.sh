#!/usr/bin/env bash
# Sourced by linux.sh on Gitee only. Never echo server URLs or signed redirects.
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

gitee_rust_setup() {
    local channel=$1 mirror_home existing=${CARGO_HOME:-$HOME/.cargo}
    # Rustup fetches the compiler, tools and three cross targets in one invocation.
    if [[ -n ${RUSTUP_DIST_SERVER:-} ]]; then
        gitee_registry_fetch 600 "Rust $channel (configured)" "${rust_install[@]}" || return 1
    else
        export RUSTUP_DIST_SERVER=https://rsproxy.cn
        gitee_registry_fetch 600 "Rust $channel (rsproxy)" "${rust_install[@]}" || {
            [[ $? == 75 ]] || return 1
            export RUSTUP_DIST_SERVER=https://static.rust-lang.org
            gitee_registry_fetch 600 "Rust $channel (official)" "${rust_install[@]}" || return 1
        }
    fi

    local -a fetch=(cargo fetch --locked --target x86_64-unknown-linux-gnu --target x86_64-unknown-linux-musl
        --target x86_64-pc-windows-gnu --target x86_64-pc-windows-msvc)
    if [[ -f "$existing/config.toml" || -f "$existing/config" || -f .cargo/config.toml || -f .cargo/config ||
          ${CARGO_NET_OFFLINE:-} == true ]]; then
        gitee_registry_fetch 300 "Cargo (configured)" "${fetch[@]}" || return 1
    else
        # Keep rustup's bin directory on PATH. Only Cargo's temporary home
        # selects the replacement registry, including for later build steps.
        mirror_home=$(mktemp -d "$tools_dir/cargo.XXXXXXXX") || return 1
        printf '%s\n' '[source.crates-io]' 'replace-with = "rsproxy"' \
            '[source.rsproxy]' 'registry = "sparse+https://rsproxy.cn/index/"' >"$mirror_home/config.toml"
        if CARGO_HOME="$mirror_home" gitee_registry_fetch 300 "Cargo (rsproxy)" "${fetch[@]}"; then
            export CARGO_HOME="$mirror_home"
        else
            [[ $? == 75 ]] || return 1
            gitee_registry_fetch 300 "Cargo (crates.io)" "${fetch[@]}" || return 1
        fi
    fi
    export CARGO_NET_OFFLINE=true
}

# Archive hashes are independent of the download site. A private override is
# authoritative and its URL must not appear in CI output.
gitee_archive() {
    local name=$1 file=$2 digest=$3 path=$4 upstream=$5 mirror=$6 custom=$7
    local source root metrics status
    local -a sources=(mirror upstream)
    if [[ -n $custom ]]; then
        [[ $custom == https://* && $custom != *[@?#[:space:]]* ]] || {
            echo "[gitee] Expected an HTTPS download root without credentials, query or fragment" >&2
            return 1
        }
        sources=(custom)
    fi
    for source in "${sources[@]}"; do
        root=${!source}
        echo "[gitee] $name ($source)" >&2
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
    local mirror=https://registry.npmmirror.com upstream=https://registry.npmjs.org
    local archive="$tools_dir/pnpm.tgz"
    # Verify the bootstrap package before npm can run any downloaded code.
    [[ $1 == pnpm@10.33.0 ]] || { echo "Update the pinned Gitee pnpm checksum" >&2; return 1; }
    gitee_archive pnpm "$archive" bfcc1bcbad279b13a516c446a75b3c58b6904b45d57a1951411015e50b751a80 \
        "pnpm/-/pnpm-${1#*@}.tgz" "$upstream" "$mirror" "${npm_config_registry:-}" || return 1
    npm install --prefix "$tools_dir" --global --offline --ignore-scripts --no-audit --no-fund "$archive" || return 1
    local -a fetch=(pnpm fetch --frozen-lockfile --ignore-scripts)
    if [[ -n ${npm_config_registry:-} ]]; then
        gitee_registry_fetch 300 "Docs (configured)" "${fetch[@]}" || return 1
    else
        export npm_config_registry=$mirror
        gitee_registry_fetch 300 "Docs (npmmirror)" "${fetch[@]}" || {
            [[ $? == 75 ]] || return 1
            export npm_config_registry=$upstream
            gitee_registry_fetch 300 "Docs (npm)" "${fetch[@]}" || return 1
        }
    fi
    export npm_config_offline=true
}
