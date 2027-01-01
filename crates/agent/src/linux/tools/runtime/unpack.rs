//! Only the selected Debian user can unpack or publish into that home. Files
//! are read from verified root-owned archives through stdin, with no network,
//! npm hooks, registry configuration changes or writes to a shared prefix.
use super::*;

pub(super) fn exists(user: &str, path: &str) -> Result<bool> {
    for flag in ["-e", "-L"] {
        match command(user, &["/usr/bin/test", flag, path])
            .status()?
            .code()
        {
            Some(0) => return Ok(true),
            Some(1) => (),
            _ => return Err(io::Error::other("test target")),
        }
    }
    Ok(false)
}

fn mkdir(user: &str, path: &str) -> Result<()> {
    run_as(user, &["/usr/bin/mkdir", "-p", "--", path])?;
    run_as(user, &["/usr/bin/test", "!", "-L", path])?;
    Ok(())
}

fn stage(
    user: &str,
    parent: &str,
    target: &str,
    prepare: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    mkdir(user, parent)?;
    require(!exists(user, target)?)?;
    let prefix = format!("{parent}/.wslctl.");
    let tmp = run_as(
        user,
        &["/usr/bin/mktemp", "-d", &format!("{prefix}XXXXXXXXXX")],
    )?;
    require(tmp.strip_prefix(&prefix).is_some_and(|suffix| {
        suffix.len() == 10 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    }))?;
    let result = (|| {
        prepare(&tmp)?;
        run_as(
            user,
            &["/usr/bin/mv", "--no-clobber", "-T", "--", &tmp, target],
        )?;
        require(!exists(user, &tmp)? && exists(user, target)?)
    })();
    if result.is_err() {
        // The generated staging directory is disposable. Never remove the destination.
        let _ = run_as(
            user,
            &["/usr/bin/rm", "-rf", "--one-file-system", "--", &tmp],
        );
    }
    result
}

fn unpack(user: &str, id: &str, archive: &Path, to: &str, offline: bool) -> Result<()> {
    let mut tar = command(
        user,
        &[
            "/usr/bin/tar",
            "--extract",
            if archive.extension().is_some_and(|v| v == "xz") {
                "--xz"
            } else {
                "--gzip"
            },
            "--no-same-owner",
            "--no-same-permissions",
            "--strip-components=1",
            "--directory",
            to,
            "--file",
            "-",
        ],
    );
    let output = tar
        .stdin(File::open(archive)?)
        .stderr(Stdio::piped())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let msg = String::from_utf8_lossy(&output.stderr);
    if [
        "No space left",
        "Disk quota",
        "Permission denied",
        "Cannot mkdir",
        "Read-only file system",
        "Input/output error",
    ]
    .iter()
    .any(|s| msg.contains(s))
    {
        return Err(io::Error::other("local archive storage"));
    }
    Err(staged_failure(id, offline))
}

// Never adopt a pre-existing, unmarked directory when completing a stopped
// publication. Only the requesting user writes inside the newly staged tree.
fn proof(user: &str, dir: &str, pin: &Pin, create: bool) -> Result<()> {
    let record = format!(
        "{dir}/.wslctl-{:x}",
        Sha256::digest(serde_json::to_vec(pin)?)
    );
    run_as(user, &["/usr/bin/test", "!", "-L", dir])?;
    run_as(user, &["/usr/bin/test", "-O", dir])?;
    if create {
        run_as(user, &["/usr/bin/mkdir", "--", &record])?;
    }
    run_as(user, &["/usr/bin/test", "!", "-L", &record])?;
    run_as(user, &["/usr/bin/test", "-d", &record])?;
    Ok(())
}

pub(super) fn node(user: &str, pin: &Pin, archive: &Path, offline: bool) -> Result<()> {
    let home = format!("/home/{user}/.fnm");
    let parent = format!("{home}/node-versions");
    let target = format!("{parent}/v{}", pin.version);
    let alias = format!("{home}/aliases/default");
    require(!exists(user, &alias)?)?;
    mkdir(user, &home)?;
    mkdir(user, &format!("{home}/aliases"))?;
    if !exists(user, &target)? {
        stage(user, &parent, &target, |tmp| {
            let installation = format!("{tmp}/installation");
            mkdir(user, &installation)?;
            unpack(user, "node", archive, &installation, offline)?;
            if node_version(user, &format!("{installation}/bin"))
                .map_err(staged_error("node", offline))?
                != pin.version
            {
                return Err(integrity("node"));
            }
            proof(user, tmp, pin, true)
        })?;
    }
    // A previous attempt may have published the exact version but stopped
    // before the alias was created. Do not replace an existing default.
    proof(user, &target, pin, false)?;
    if node_version(user, &format!("{target}/installation/bin"))? != pin.version {
        return Err(integrity("node"));
    }
    require(!exists(user, &alias)?)?;
    run_as(
        user,
        &[
            "/usr/bin/ln",
            "-sT",
            &format!("{target}/installation"),
            &alias,
        ],
    )?;
    require(run_as(user, &[BINARY, "default"])? == format!("v{}", pin.version))?;
    Ok(())
}

pub(super) fn pnpm(
    user: &str,
    pin: &Pin,
    bin: &str,
    files: &[PathBuf],
    offline: bool,
) -> Result<()> {
    let prefix = format!("/home/{user}/.fnm/aliases/default");
    let parent = format!("{prefix}/lib/node_modules");
    let target = format!("{parent}/pnpm");
    let native = pin.platform.is_some();
    let names = if native {
        vec![
            ("pn", "pn"),
            ("pnpx", "pnpx"),
            ("pnx", "pnx"),
            ("pnpm", "pnpm"),
        ]
    } else {
        vec![("pnpx", "bin/pnpx.mjs"), ("pnpm", "bin/pnpm.mjs")]
    };
    // pnpm is the final link, so a partially published installation never
    // looks complete. A resumed install may only reuse matching links.
    for (name, relative) in &names {
        let path = format!("{bin}/{name}");
        if exists(user, &path)? {
            require(
                run_as(user, &["/usr/bin/readlink", &path])?
                    == format!("../lib/node_modules/pnpm/{relative}"),
            )?;
        }
    }
    let entry = if native { "pnpm" } else { "bin/pnpm.mjs" };
    if !exists(user, &target)? {
        stage(user, &parent, &target, |tmp| {
            unpack(user, "pnpm", &files[0], tmp, offline)?;
            if native {
                let platform = format!("{tmp}/node_modules/@pnpm/exe.linux-x64");
                mkdir(user, &platform)?;
                unpack(user, "pnpm", &files[1], &platform, offline)?;
                for (_, relative) in &names {
                    // Replace only the placeholders from the verified wrapper
                    // in the newly created staging directory.
                    run_as(
                        user,
                        &[
                            "/usr/bin/ln",
                            "-fT",
                            &format!("{platform}/pnpm"),
                            &format!("{tmp}/{relative}"),
                        ],
                    )?;
                }
            }
            if run_as(user, &[&format!("{tmp}/{entry}"), "--version"])
                .map_err(staged_error("pnpm", offline))?
                != pin.version
            {
                return Err(integrity("pnpm"));
            }
            proof(user, tmp, pin, true)
        })?;
    }
    proof(user, &target, pin, false)?;
    if run_as(user, &[&format!("{target}/{entry}"), "--version"])? != pin.version {
        return Err(integrity("pnpm"));
    }
    for (name, relative) in names {
        let path = format!("{bin}/{name}");
        if !exists(user, &path)? {
            run_as(
                user,
                &[
                    "/usr/bin/ln",
                    "-sT",
                    &format!("../lib/node_modules/pnpm/{relative}"),
                    &path,
                ],
            )?;
        }
    }
    Ok(())
}
