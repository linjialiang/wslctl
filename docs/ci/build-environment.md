# Build environment

Use a clean x86-64 Linux worker. Cloud jobs run `bash scripts/ci/build/pipeline.sh` with a mode and platform. It sources `scripts/ci/setup/linux.sh` to install tools on a disposable Debian or Ubuntu runner. The runner must allow root or passwordless sudo for package installation.

## Dependencies

- APT supplies build-essential, Git, curl, CA certificates, pkg-config, fontconfig, CJK fonts, LLVM, Clang, MinGW-w64, windres, ZIP, unzip and XZ.
- Rustup reads `rust-toolchain.toml` for Rust 1.90.0, Clippy and rustfmt. Targets are `x86_64-unknown-linux-musl`, `x86_64-pc-windows-gnu` and `x86_64-pc-windows-msvc`.
- Setup verifies the Linux Node.js 24.24.0 archive and installs the pnpm version pinned by `package.json`. Dependency installation uses `pnpm-lock.yaml` and `Cargo.lock`.
- The cloud bootstrap downloads the pinned rustup installer only when rustup is missing. A new worker needs access to the OS package sources, Rust distribution and crates registry, Node.js, npm and GitHub releases.

## Caches and mirrors

On [Gitee Go](gitee.md#build-resources-and-downloads), Rustup and Cargo try rsproxy first. Node.js and pnpm use npmmirror. Per source, the bootstrap archives each get 180 seconds, Rustup gets 600 seconds for the toolchain and cross targets, and Cargo and pnpm each get 300 seconds to fetch dependencies. A network failure on a default mirror triggers a retry upstream. Explicit source settings take precedence and disable that fallback for the configured download.

Gitee fetches the locked Cargo and pnpm dependencies before validation and uses the selected caches offline during the build. When changing `packageManager`, also update the pnpm version and verified tarball SHA-256 in `scripts/ci/setup/gitee-tools.sh`.

For a trusted mirror, configure `RUSTUP_DIST_SERVER`, `RUSTUP_UPDATE_ROOT`, `WSLCTL_NODE_DIST` (the Node distribution root) or `npm_config_registry` in the worker environment. Set Cargo registry replacement in the worker's Cargo config. Cache downloaded Cargo registries and the pnpm store by platform, toolchain and lockfile digest. Use separate caches for untrusted PRs and releases.

The default build fetches the upstream Linux x64 fnm ZIP at the version in `catalog/base.json`. If a worker cannot reach GitHub, copy the verified original ZIP to a trusted HTTPS mirror and set `WSLCTL_FNM_URL` to its full URL without credentials or query parameters. For a preloaded copy, point `WSLCTL_FNM_CACHE` to an absolute file path. The helper checks length and digest, atomically creates the ignored `assets/fnm/fnm-linux.zip`, and verifies bundled source and the Oh My Zsh snapshot before compiling. A corrupted copy stops the build.

## Isolated local check

Use an already prepared worker. Run the following from the repository root. The packaged version is marked as a local working tree build.

~~~sh
node scripts/ci/setup/resources.mjs
bash scripts/ci/build/validate.sh
node scripts/ci/package/bundle.mjs --local
~~~

Validation runs the release simulations, Rust checks, document checks and Windows build. For a focused release build use `bash scripts/ci/build/windows.sh`. This builds the Linux agent first and passes its absolute path to Cargo as `WSLCTL_AGENT`. The packager verifies the PE architecture, both subsystems, the embedded agent, ZIP contents and SHA-256 manifest. Output goes to `dist/`. See [release workflow](release.md).
