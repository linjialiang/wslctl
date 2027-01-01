# Build environment

Use a clean x86-64 Linux worker. Cloud jobs run `bash scripts/ci/build/pipeline.sh` with a mode and platform. It sources `scripts/ci/setup/linux.sh` to install tools on a disposable Debian or Ubuntu runner. The runner must allow root or passwordless sudo for package installation.

## Dependencies

- APT supplies build-essential, Git, curl, CA certificates, pkg-config, fontconfig, CJK fonts, LLVM, Clang, MinGW-w64, windres, ZIP, unzip and XZ.
- Rustup reads `rust-toolchain.toml` for Rust 1.90.0, Clippy and rustfmt. Targets are `x86_64-unknown-linux-musl`, `x86_64-pc-windows-gnu` and `x86_64-pc-windows-msvc`.
- Setup verifies the Linux Node.js 24.24.0 archive and installs the pnpm version pinned by `package.json`. Dependency installation uses `pnpm-lock.yaml` and `Cargo.lock`.
- The cloud bootstrap downloads the pinned rustup installer only when rustup is missing. A new worker needs access to the OS package sources, Rust distribution and crates registry, Node.js and npm.

## Caches and mirrors

On [Gitee Go](gitee.md#build-resources-and-downloads), network failures and timeouts move the build to the next source in the table. An explicit setting selects only that source for the corresponding download. Integrity, TLS verification or lockfile errors stop the build. These defaults leave GitHub, CNB and the application's runtime mirror choices unchanged.

| Resource | Default order | Limit per source | Override |
| --- | --- | --- | --- |
| Rustup installer | rsproxy → Tencent Cloud → Rust | 180 s | `RUSTUP_UPDATE_ROOT` |
| Rust toolchain and cross targets | rsproxy → Tencent Cloud → Rust | 600 s | `RUSTUP_DIST_SERVER` |
| Cargo sparse index and crates | rsproxy → USTC → crates.io | 300 s | Cargo source configuration |
| Node.js distribution including npm | npmmirror → Tencent Cloud → Node.js | 180 s | `WSLCTL_NODE_DIST` |
| pnpm archive | npmmirror → Tencent Cloud → npm | 180 s | `npm_config_registry` or `NPM_CONFIG_REGISTRY` |
| Handbook dependencies | npmmirror → Tencent Cloud → npm | 300 s | `npm_config_registry` or `NPM_CONFIG_REGISTRY` |

The GitHub URL `registry+https://github.com/rust-lang/crates.io-index` in `Cargo.lock` identifies crates.io. Cargo source replacement lets the worker fetch the same locked packages through a mirror without editing the lockfile.

After prefetching dependencies, Gitee sets `CARGO_NET_OFFLINE=true` and runs `pnpm install --frozen-lockfile --offline --ignore-scripts`. npm audits and update prompts are disabled. When changing `packageManager`, also update the pnpm version and verified tarball SHA-256 in `scripts/ci/setup/gitee-tools.sh`.

Cache downloaded Cargo registries and the pnpm store by platform, toolchain and lockfile digest. Use separate caches for untrusted PRs and releases.

## fnm archive

The resource helper verifies and reuses `assets/fnm/fnm-linux.zip` when present. If this Git-ignored file is absent, it selects the first applicable source in this order.

1. `WSLCTL_FNM_CACHE`, the absolute path to a preloaded original ZIP.
2. `WSLCTL_FNM_URL`, the full HTTPS URL of a trusted mirror without credentials, query parameters or a fragment.
3. Gitee Go uses `scripts/ci/vendor/fnm-v1.39.0-linux-x64.zip` from the checkout. GitHub, CNB and ordinary local builds download the pinned Linux x64 ZIP from GitHub Releases.

Before atomically creating the build file, the helper checks that the ZIP is 3,360,953 bytes and its SHA-256 matches `catalog/base.json`. It also verifies the matching source archive and Oh My Zsh snapshot. If the selected local archive is missing or corrupt, the build stops without switching sources.

To upgrade fnm, verify the original Linux x64 ZIP against the upstream release metadata and commit it under the new versioned filename in `scripts/ci/vendor/` using regular Git. Update the catalog version and digest, the expected ZIP size and source digest in the helper, the corresponding source and license in `assets/fnm/`, and the tests together.

## Offline resources

Run `node scripts/ci/setup/resources.mjs` to prepare the Debian x64 software. The versions used to build the handbook and those shipped in the offline GUI have separate pins.

- The script verifies existing files in `assets/offline/` first. Set `WSLCTL_RUNTIME_CACHE` to a preloaded directory containing the original `node.tar.xz`, `pnpm.tgz` and `native.tgz` inputs. The last two come from pnpm and the matching `@pnpm/exe.linux-x64`. An incomplete explicit cache stops the build.
- Without local inputs or a configured cache, Gitee tries npmmirror, Tencent and then upstream. Other builders use Node.js and npm directly. The script checks sizes, Node.js SHA-256 and both npm SHA-512 SRI values, repacks the native dependency with `xz -6 -T1` and verifies its digest. Review `catalog/base.json`, expected sizes in the script, notices and tests together when updating versions.
- Only `wslctl-offline.exe` includes the four developer tools. Download the Microsoft WSL installer separately. During release preparation run `node scripts/ci/setup/wsl.mjs`, then review the three asset URLs, sizes and hashes in `catalog/wsl.json` and verify the new package layout. Builds generate download instructions from the committed pins.

## Isolated local check

Use an already prepared worker. Run the following from the repository root. The packaged version is marked as a local working tree build.

~~~sh
node scripts/ci/setup/resources.mjs
bash scripts/ci/build/validate.sh
node scripts/ci/package/bundle.mjs --local
~~~

Validation runs the release simulations, Rust checks, document checks and Windows build. For a focused release build use `bash scripts/ci/build/windows.sh`. This builds the Linux agent first and passes its absolute path to Cargo as `WSLCTL_AGENT`. The packager verifies the PE architecture, both subsystems, the shared agent, offline resource isolation, the generated README and the SHA-256 manifest. Output goes to `dist/`. See [release workflow](release.md).
