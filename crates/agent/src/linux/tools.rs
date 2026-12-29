use super::*;
use sha2::{Digest, Sha256};

fn git(user: &str, write: bool, req: &Request) -> Result<()> {
    for account in ["root", user] {
        for (key, value) in [
            ("core.autocrlf", "input"),
            ("core.quotepath", "false"),
            ("core.editor", "vim"),
            ("init.defaultBranch", "main"),
            ("pull.rebase", "false"),
            ("color.ui", "true"),
        ] {
            if key == "core.editor" && !req.selection.has("vim") {
                continue;
            }
            let get =
                || command(account, &["git", "config", "--global", "--get-all", key]).output();
            let existing = get()?;
            if existing.status.code() == Some(1) && write {
                run_as(account, &["git", "config", "--global", key, value])?;
            }
            let actual = get()?;
            require(actual.status.success() && actual.stdout == format!("{value}\n").as_bytes())?;
        }
        let helpers = command(
            account,
            &[
                "git",
                "config",
                "--global",
                "--get-all",
                "credential.helper",
            ],
        )
        .output()?;
        require(
            helpers.status.code() == Some(1)
                || (helpers.status.success()
                    && !String::from_utf8_lossy(&helpers.stdout)
                        .lines()
                        .any(|s| s.split_whitespace().next() == Some("store"))),
        )?;
    }
    identity(user, write, req)
}
fn append(user: &str, path: &str, text: &str) -> Result<()> {
    run_as(user, &["test", "!", "-L", path])?;
    let mut child = command(user, &["tee", "-a", "--", path])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(text.as_bytes());
    require(child.wait()?.success())?;
    sent
}
fn identity(user: &str, write: bool, req: &Request) -> Result<()> {
    let mut missing = String::new();
    for key in ["name", "email"] {
        let get = || {
            command(
                user,
                &[
                    "git",
                    "config",
                    "--global",
                    "--get-all",
                    &format!("user.{key}"),
                ],
            )
            .output()
        };
        let out = get()?;
        let expected = req
            .identity
            .as_ref()
            .map(|i| if key == "name" { &i.name } else { &i.email });
        if out.status.code() == Some(1) && write {
            let value = expected.ok_or_else(|| io::Error::other("identity"))?;
            let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
            missing.push_str(&format!("\t{key} = \"{escaped}\"\n"));
        } else {
            require(
                out.status.success()
                    && out.stdout.len() > 1
                    && out.stdout.iter().filter(|b| **b == b'\n').count() == 1
                    && expected.is_none_or(|v| out.stdout == format!("{v}\n").as_bytes()),
            )?;
        }
    }
    if !missing.is_empty() {
        append(
            user,
            &format!("/home/{user}/.gitconfig"),
            &format!("\n[user]\n{missing}"),
        )?;
        return identity(user, false, req);
    }
    Ok(())
}
fn render(req: &Request) -> String {
    let mut enabled = true;
    let mut body = String::new();
    for line in include_str!("../../../../templates/zsh/zshrc").lines() {
        if let Some(id) = line.strip_prefix("# @") {
            enabled = id == "always" || req.selection.has(id);
            continue;
        }
        if !enabled {
            body.push_str("# ")
        }
        body.push_str(if req.pending && line.starts_with("plugins=") {
            "plugins=(z colored-man-pages)"
        } else {
            line
        });
        body.push('\n');
    }
    body
}
fn zsh(user: &str, c: &Component, write: bool, req: &Request) -> Result<()> {
    if req.selection.has("ohmyzsh") {
        omz::install(&c.versions["ohmyzsh"], write, req)?;
    }
    let body = render(req);
    let template = format!("/var/lib/wslctl/zshrc-{:x}", Sha256::digest(&body));
    managed(Path::new(&template), &body, write)?;
    for account in ["root", user] {
        let path = if account == "root" {
            "/root/.zshrc".to_owned()
        } else {
            format!("/home/{user}/.zshrc")
        };
        run_as(account, &["test", "!", "-L", &path])?;
        if write {
            let exists = run_as(account, &["test", "-e", &path]).is_ok();
            if exists && run_as(account, &["cmp", "-s", &template, &path]).is_err() {
                let current = run_as(account, &["sha256sum", &path])?;
                let hash = current.split_whitespace().next().unwrap_or_default();
                require(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))?;
                let old = format!("/var/lib/wslctl/zshrc-{hash}");
                require(regular(Path::new(&old))?)?;
                run_as(account, &["cmp", "-s", &old, &path])?;
                run_as(account, &["cp", "--remove-destination", &template, &path])?;
            } else if !exists {
                run_as(account, &["cp", "--no-clobber", &template, &path])?;
            }
        }
        run_as(account, &["cmp", "-s", &template, &path])?;
        let ready =
            || -> Result<bool> { Ok(run(&["getent", "passwd", account])?.ends_with(":/bin/zsh")) };
        if write && !ready()? {
            apply(&["usermod", "--shell", "/bin/zsh", account])?;
        }
        require(ready()?)?;
    }
    Ok(())
}
fn service(name: &str, write: bool) -> Result<()> {
    if write {
        apply(&["systemctl", "enable", "--now", name])?
    }
    apply(&["systemctl", "is-enabled", "--quiet", name])?;
    apply(&["systemctl", "is-active", "--quiet", name])
}
fn ssh(write: bool) -> Result<()> {
    if write {
        apply(&["ssh-keygen", "-A"])?;
    }
    service("ssh", write)?;
    apply(&["sshd", "-t"])?;
    let cfg = run(&["sshd", "-T"])?;
    let mut found = false;
    for port in cfg.lines().filter_map(|line| line.strip_prefix("port ")) {
        let n = port.parse::<u16>().map_err(io::Error::other)?;
        require(n > 0 && run(&["ss", "-Hlntp", "sport", "=", &format!(":{n}")])?.contains("sshd"))?;
        found = true;
    }
    require(found)
}
fn docker(user: &str, write: bool, req: &Request) -> Result<()> {
    service("docker", write)?;
    if write {
        apply(&["usermod", "-aG", "docker", user])?
    }
    require(
        run(&["id", "-nG", user])?
            .split_whitespace()
            .any(|s| s == "docker"),
    )?;
    let socket = "unix:///var/run/docker.sock";
    if req.selection.has("compose") {
        let version = run_as(
            user,
            &[
                "/usr/bin/docker",
                "--host",
                socket,
                "compose",
                "version",
                "--short",
            ],
        )?;
        require(
            version
                .trim_start_matches('v')
                .split('.')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n >= 2),
        )?;
    }
    if req.selection.has("buildx") {
        run_as(
            user,
            &["/usr/bin/docker", "--host", socket, "buildx", "version"],
        )?;
    }
    for attempt in 0..=15 {
        if run_as(
            user,
            &[
                "/usr/bin/docker",
                "--host",
                socket,
                "info",
                "--format",
                "{{.ServerVersion}}",
            ],
        )
        .is_ok_and(|v| !v.is_empty())
        {
            return Ok(());
        }
        if attempt == 15 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2))
    }
    Err(io::Error::other("docker"))
}
mod runtime;

pub(super) fn component(c: &Component, user: &str, write: bool, req: &Request) -> Result<()> {
    match c.id.as_str() {
        "git" => git(user, write, req),
        "zsh" => zsh(user, c, write, req),
        "ssh" => ssh(write),
        "docker" => docker(user, write, req),
        "fnm" => runtime::install(user, c, write, req),
        _ => Err(io::Error::other("unknown")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variants() {
        for (s, pending, plugin) in [
            ("zsh", false, "# plugins=(git z colored-man-pages)"),
            ("ohmyzsh", true, "plugins=(z colored-man-pages)"),
            ("ohmyzsh", false, "plugins=(git z colored-man-pages)"),
        ] {
            let body = render(&Request {
                selection: wslctl_engine::Selection::parse(s).unwrap(),
                pending,
                ..Default::default()
            });
            assert!(body.lines().any(|l| l == plugin));
            assert!(
                body.contains("# alias l=")
                    && body.contains("# source /usr/share/zsh-autosuggestions")
                    && body.contains("%F{green}%n")
            );
        }
    }
}
