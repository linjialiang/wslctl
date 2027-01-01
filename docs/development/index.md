# Build from source

Use an isolated x86-64 Linux build environment. Read the repository README, [architecture](architecture.md), [security rules](security.md) and [acceptance checklist](testing.md) first. Confirm the branch, local changes and authorized operations before each task. Development targets `main`. The source baseline is the `rust` branch of WSL DevKit at `v3.0.0-alpha.26`, with separate Git history.

## Prepare the build

Use the pinned Rust 1.90.0 toolchain, Clippy, rustfmt, MinGW-w64 (including windres), LLVM (clang, llvm-ar, llvm-rc), binutils, curl, GNU tar, gzip, xz, Node.js 24 and pnpm 10.33.0. The [build environment](../ci/build-environment.md) lists runner preparation and caches. Only install dependencies in your authorized build environment.

~~~sh
rustup target add x86_64-unknown-linux-musl x86_64-pc-windows-gnu x86_64-pc-windows-msvc
node scripts/ci/setup/resources.mjs
~~~

Run resource preparation before Clippy, tests or builds. It checks the bundled source and checksum files, then downloads the pinned fnm archive to an ignored path. Set `WSLCTL_FNM_CACHE` to the full file path of a preloaded upstream ZIP for an offline cache hit. The same size and digest checks apply.

The script also prepares Node.js, pnpm and its native dependency for Linux x64. See [offline resources](../ci/build-environment.md#offline-resources) to preload a verified cache.

## Build the three programs

~~~sh
bash scripts/ci/build/windows.sh
node scripts/ci/package/bundle.mjs --local
~~~

The build script compiles `wslctl-agent` for musl, verifies the static ELF and sets `WSLCTL_AGENT` to that file before building both GUIs and the CLI for Windows GNU. See `target/x86_64-pc-windows-gnu/release/` or the selected Cargo target directory. The local package contains `wslctl.exe`, `wslctl-offline.exe`, `wslctl-cli.exe`, `README.md` and `SHA256SUMS` in `dist/`. The [main branch workflows](../ci/release.md) publish new versions.

## Work on the handbook

~~~sh
pnpm install --frozen-lockfile
pnpm docs:dev
~~~

The development server binds to loopback. Stop it after review. Use `pnpm docs:check` and `pnpm docs:build`, then `pnpm docs:preview` to inspect the generated site. See [translation conventions](i18n.md) before adding a route.
