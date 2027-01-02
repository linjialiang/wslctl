use serde_json::Value;
use std::process::Command;

fn invoke(args: &[&str], code: i32) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_wslctl-cli"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    assert!(result.stderr.is_empty());
    let response: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(response["code"], code);
    assert_eq!(response["ok"], code == 0);
    response
}

#[test]
fn setting_the_default_requires_one_target_and_explicit_noninteractive_consent() {
    for options in [
        &["--dry-run"][..],
        &["--distro", "", "--dry-run"],
        &["--distro", "A", "--distro", "B", "--dry-run"],
        &["--distro", "A", "--all", "--dry-run"],
        &["--distro", "A", "--yes", "--dry-run"],
        &["--distro", "A"],
    ] {
        let mut args = vec!["set-default", "--json"];
        args.extend_from_slice(options);
        assert_eq!(invoke(&args, 2)["errorCode"], "cli.invalid");
    }
    #[cfg(not(windows))]
    for flag in ["--dry-run", "--yes"] {
        let args = ["set-default", "--distro", "Debian-work", flag, "--json"];
        assert_eq!(invoke(&args, 1)["errorCode"], "windows.unsupported");
    }
}

#[test]
fn stopping_is_explicit_and_guest_inspection_requires_a_single_named_target() {
    let stop = invoke(&["stop", "--distro", "Debian-lab", "--json"], 2);
    assert_eq!(stop["errorCode"], "cli.invalid");
    for args in [
        &["stop", "--distro", "one", "--yes", "--dry-run"][..],
        &["stop", "--dry-run"],
        &["stop", "--distro", "one", "--distro", "two", "--dry-run"],
        &["recovery", "inspect-guest"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_wslctl-cli"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
    }
    #[cfg(not(windows))]
    for args in [
        &["stop", "--distro", "Debian-lab", "--dry-run", "--json"][..],
        &[
            "recovery",
            "inspect-guest",
            "--distro",
            "Debian-lab",
            "--json",
        ],
    ] {
        assert_eq!(invoke(args, 1)["errorCode"], "windows.unsupported");
    }
}
#[test]
fn library_writes_require_confirmation_and_an_unambiguous_target() {
    for args in [
        &["prepare-wsl"][..],
        &["prepare-wsl", "--update"],
        &["prepare-wsl", "--web-download", "--yes"],
        &[
            "prepare-wsl",
            "--update",
            "--web-download",
            "--wsl-msi",
            "github",
            "--yes",
        ],
        &["resume", "--web-download", "--wsl-msi", "github", "--yes"],
        &[
            "install-native",
            "--distribution",
            "Ubuntu",
            "--distro",
            "lab",
            "--root",
            r"D:\WSL",
        ],
        &["link", "--distro", "lab", "--path", r"D:\WSL\lab\ext4.vhdx"],
        &["autostart", "--distro", "lab", "--yes"],
        &[
            "autostart",
            "--distro",
            "lab",
            "--enable",
            "--disable",
            "--yes",
        ],
        &[
            "autostart",
            "--distro",
            "lab",
            "--enable",
            "--yes",
            "--dry-run",
        ],
        &["autostart", "--distro", "lab", "--enable"],
    ] {
        let mut argv = args.to_vec();
        argv.push("--json");
        assert_eq!(invoke(&argv, 2)["errorCode"], "cli.invalid");
    }
}
#[test]
fn new_install_name_is_generated_once_and_overridable() {
    for args in [
        &["install", "--windows-only", "--dry-run", "--json"][..],
        &[
            "install",
            "--components",
            "none",
            "--dry-run",
            "--user",
            "dev",
            "--json",
        ][..],
    ] {
        let result = invoke(args, 0);
        let plan = &result["plan"];
        let name = plan["distro"].as_str().unwrap();
        let suffix = name.strip_prefix("Debian-").unwrap();
        assert_eq!(suffix.len(), 8);
        assert!(
            suffix
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        assert!(plan["installLocation"].as_str().unwrap().ends_with(name));
        assert_eq!(plan["distribution"], "Debian");
    }
    let explicit = invoke(
        &[
            "install",
            "--windows-only",
            "--dry-run",
            "--json",
            "--distro",
            "Lab.02",
            "--install-location",
            r"D:\Data\Custom",
        ],
        0,
    );
    assert_eq!(explicit["plan"]["distro"], "Lab.02");
    assert_eq!(explicit["plan"]["installLocation"], r"D:\Data\Custom");
    for name in ["Legacy", "docker-desktop", "aux.txt", "dev.", "a/b"] {
        invoke(
            &[
                "install",
                "--windows-only",
                "--dry-run",
                "--json",
                "--distro",
                name,
            ],
            2,
        );
    }
    invoke(&["resume", "--json", "--wsl-msi", r"\\host\bad.msi"], 2);
}
#[test]
fn gui_exe_accepts_redirected_cli_calls() {
    let result = Command::new(env!("CARGO_BIN_EXE_wslctl"))
        .args(["list", "--json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["mode"],
        "list"
    );
}

#[test]
fn matches_list() {
    let list = invoke(&["list", "--json"], 0);
    let preview = invoke(
        &[
            "--json",
            "install",
            "--profile",
            "base",
            "--dry-run",
            "--user",
            "dev",
            "--distro",
            "Demo",
        ],
        0,
    );
    let p = &preview["plan"];
    assert_eq!(p["user"], "dev");
    assert_eq!(p["distro"], "Demo");
    assert_eq!(p["windows"], list["catalogs"]["windows"]["items"]);
    let mut base = list["catalogs"]["base"]["items"].clone();
    let docker = base
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["id"] == "docker")
        .unwrap();
    docker["packages"]
        .as_array_mut()
        .unwrap()
        .retain(|pkg| pkg != "curl");
    for (field, key) in [
        ("versions", "gitea"),
        ("sha256", "gitea"),
        ("sha256", "giteaImage"),
    ] {
        let fields = docker[field].as_object_mut().unwrap();
        assert!(fields.remove(key).is_some());
        if fields.is_empty() {
            docker.as_object_mut().unwrap().remove(field);
        }
    }
    assert_eq!(p["base"], base);
    assert_eq!(p["gitCredentialStore"], true);
    assert_eq!(p["downloadSources"]["docker"], "official");
    assert!(p["gitea"].is_null());
}

#[test]
fn services_are_explicit_and_never_expose_a_password() {
    let preview = |options: &[&str], code| {
        let mut args = vec![
            "install",
            "--dry-run",
            "--user",
            "dev",
            "--json",
            "--components",
        ];
        args.extend_from_slice(options);
        invoke(&args, code)
    };
    let local = preview(&["gitea"], 0);
    let p = &local["plan"];
    assert_eq!(p["components"], serde_json::json!(["docker", "gitea"]));
    assert_eq!(p["giteaUrl"], "http://localhost:3000/");
    assert_eq!(p["gitea"]["sshPort"], 2222);
    assert_eq!(p["downloadSources"]["docker"], "official");
    assert!(p["gitCredentialStore"].is_null());
    assert!(
        p["packages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "curl")
    );
    for source in [
        "official",
        "domestic",
        "daocloud",
        "1ms",
        "dockerproxy",
        "dockerproxy-cool",
        "1panel",
    ] {
        let lan = preview(
            &[
                "git,gitea",
                "--git-credential-store",
                "off",
                "--docker-source",
                source,
                "--gitea-access",
                "lan",
                "--gitea-host",
                "192.168.9.2",
                "--gitea-web-port",
                "4443",
                "--gitea-ssh-port",
                "2022",
            ],
            0,
        );
        assert_eq!(lan["plan"]["gitCredentialStore"], false);
        assert_eq!(lan["plan"]["downloadSources"]["docker"], source);
        assert_eq!(lan["plan"]["giteaUrl"], "https://192.168.9.2:4443/");
        assert_eq!(lan["plan"]["gitea"]["sshPort"], 2022);
        assert!(!lan.to_string().contains("gitea_password"));
    }
    for invalid in [
        &["git", "--docker-source", "official"][..],
        &["docker", "--git-credential-store", "off"],
        &["docker", "--gitea-access", "local"],
        &["docker", "--docker-source", "other"],
        &["docker", "--docker-source", "https://docker.1ms.run"],
        &["gitea", "--gitea-access", "lan"],
        &["gitea", "--gitea-host", "git.lan"],
        &["gitea", "--gitea-web-port", "2222"],
        &["gitea", "--gitea-ssh-port", "0"],
    ] {
        assert_eq!(preview(invalid, 2)["errorCode"], "cli.invalid");
    }
    assert_eq!(
        invoke(
            &["gitea", "initial-password", "--distro", "Demo", "--json"],
            2
        )["errorCode"],
        "cli.invalid"
    );
}

#[test]
fn never_claim_an_installation() {
    for args in [
        &["install", "--json"][..],
        &["install", "--dry-run", "--profile", "full", "--json"],
        &["install", "--dry-run", "--user", "root", "--json"],
        &["install", "--dry-run", "--services", "all", "--json"],
        &["install", "--dry-run", "--distro", "../other", "--json"],
    ] {
        let e = invoke(args, 2);
        assert_eq!(e["errorCode"], "cli.invalid");
        assert!(e.get("plan").is_none());
    }
}

#[test]
fn windows_preview_excludes_guest_configuration() {
    let r = invoke(
        &[
            "install",
            "--windows-only",
            "--install-location",
            r"D:\Linux 环境\Test",
            "--distro",
            "Test",
            "--dry-run",
            "--json",
        ],
        0,
    );
    assert_eq!(r["stage"], "plan");
    assert_eq!(r["plan"]["installLocation"], r"D:\Linux 环境\Test");
    assert_eq!(r["plan"]["windows"].as_array().unwrap().len(), 3);
    assert_eq!(r["plan"]["windows"][2]["id"], "import");
    assert!(r["plan"].get("base").is_none());
    assert_eq!(r["rebootRequired"], false);
}

#[test]
fn reject_unconfirmed_writes_and_ambiguous_scope() {
    for args in [
        &["install", "--windows-only", "--json"][..],
        &[
            "install",
            "--windows-only",
            "--profile",
            "base",
            "--dry-run",
            "--json",
        ],
        &["install", "--windows-only", "--dry-run", "--yes", "--json"],
        &[
            "install",
            "--windows-only",
            "--dry-run",
            "--install-location",
            r"C:\data\..\test",
            "--json",
        ],
        &[
            "install",
            "--windows-only",
            "--dry-run",
            "--install-location",
            r"\\server\share",
            "--json",
        ],
        &["resume", "--json"],
        &["resume", "--yes", "--distro", "other", "--json"],
        &["check", "--json"],
    ] {
        assert_eq!(invoke(args, 2)["errorCode"], "cli.invalid")
    }
}
#[cfg(not(windows))]
#[test]
fn no_simulated_success_on_linux() {
    for args in [
        &["doctor", "--json"][..],
        &["check", "--windows-only", "--json"],
        &["install", "--windows-only", "--yes", "--json"],
        &["resume", "--yes", "--json"],
    ] {
        assert_eq!(invoke(args, 1)["errorCode"], "windows.unsupported")
    }
}

#[test]
fn base_requires_explicit_user_and_scope() {
    for args in [
        &["install", "--user", "dev", "--yes", "--json"][..],
        &["install", "--profile", "base", "--yes", "--json"],
        &["configure", "--user", "dev", "--json"],
        &["configure", "--user", "root", "--yes", "--json"],
        &["check", "--profile", "base", "--json"],
        &["check", "--windows-only", "--user", "dev", "--json"],
    ] {
        assert_eq!(invoke(args, 2)["errorCode"], "cli.invalid")
    }
    let plan = invoke(
        &[
            "install",
            "--profile",
            "base",
            "--user",
            "dev",
            "--install-location",
            r"D:\新环境\demo",
            "--dry-run",
            "--json",
        ],
        0,
    );
    assert_eq!(plan["plan"]["base"].as_array().unwrap().len(), 8);
    assert_eq!(plan["plan"]["installLocation"], r"D:\新环境\demo");
}
#[cfg(not(windows))]
#[test]
fn deny_non_windows_guest_mutation() {
    for args in [
        &[
            "install",
            "--profile",
            "base",
            "--user",
            "dev",
            "--yes",
            "--json",
        ][..],
        &["configure", "--user", "dev", "--yes", "--json"],
        &["check", "--profile", "base", "--user", "dev", "--json"],
    ] {
        assert_eq!(invoke(args, 1)["errorCode"], "windows.unsupported")
    }
}

#[test]
fn management_rejects_implicit_or_ambiguous_deletion() {
    for args in [
        vec![
            "uninstall",
            "--distro",
            "Demo",
            "--backup-dir",
            "D:\\B",
            "--yes",
        ],
        vec![
            "uninstall",
            "--distro",
            "Demo",
            "--backup-dir",
            "D:\\B",
            "--confirm-name",
            "Other",
            "--yes",
        ],
        vec![
            "uninstall",
            "--distro",
            "Demo",
            "--backup-dir",
            "D:\\B",
            "--confirm-name",
            "Demo",
        ],
        vec!["backup", "--output", "D:\\B", "--yes"],
        vec!["backup", "--distro", "Demo", "--output", "D:\\B"],
        vec![
            "restore",
            "--distro",
            "Demo",
            "--source",
            "D:\\B",
            "--install-location",
            "D:\\WSL",
        ],
    ] {
        let mut cmd = args;
        cmd.push("--json");
        invoke(&cmd, 2);
    }
}

#[test]
#[cfg(not(windows))]
fn diagnostics_does_not_fabricate_a_windows_report() {
    let result = invoke(&["diagnostics", "--json"], 1);
    assert_eq!(result["errorCode"], "windows.unsupported");
    assert!(result["diagnostics"].is_null());
}

#[test]
fn uninstall_requires_explicit_scope_policy_and_confirmation() {
    for extra in [
        "--all --no-backup --yes",
        "--all --distro A --no-backup --dry-run",
        "--all --backup-dir backups --no-backup --dry-run",
        "--all --dry-run",
        "--no-backup --dry-run",
        "--distro A --distro B --no-backup --yes --confirm-name A",
    ] {
        let mut args = vec!["uninstall", "--json"];
        args.extend(extra.split_whitespace());
        invoke(&args, 2);
    }
}

#[test]
fn stale_cleanup_requires_one_name_registration_and_explicit_consent() {
    let id = "{01234567-abcd-4321-9876-0123456789ab}";
    for extra in [
        "--dry-run",
        "--distro A --distro B --dry-run",
        "--distro A --all --dry-run",
        "--distro A --purge --dry-run",
        "--distro A --backup-dir backups --dry-run",
        "--distro A --yes --dry-run",
        "--distro A --no-backup --confirm-name A --yes",
    ] {
        let mut args = vec!["cleanup-stale", "--json"];
        args.extend(extra.split_whitespace());
        assert_eq!(invoke(&args, 2)["errorCode"], "cli.invalid");
    }
    let command = [
        "cleanup-stale",
        "--distro",
        "Lab",
        "--registration-id",
        id,
        "--json",
    ];
    for flags in [
        "--no-backup --yes",
        "--confirm-name Lab --yes",
        "--confirm-name lab --no-backup --yes",
        "--confirm-name Lab --no-backup",
    ] {
        let mut args = command.to_vec();
        args.extend(flags.split_whitespace());
        assert_eq!(invoke(&args, 2)["errorCode"], "cli.invalid");
    }
    #[cfg(not(windows))]
    {
        let preview = ["cleanup-stale", "--distro", "Lab", "--dry-run", "--json"];
        assert_eq!(invoke(&preview, 1)["errorCode"], "windows.unsupported");
        let mut args = command.to_vec();
        args.extend([
            "--confirm-name",
            "Lab",
            "--no-backup",
            "--allow-external",
            "--new-default",
            "Keep",
            "--yes",
        ]);
        assert_eq!(invoke(&args, 1)["errorCode"], "windows.unsupported");
    }
}

#[cfg(not(windows))]
#[test]
fn uninstall_preview_accepts_multiple_or_all() {
    invoke(
        &["uninstall", "--json", "--all", "--no-backup", "--dry-run"],
        1,
    );
    invoke(
        &[
            "uninstall",
            "--json",
            "--distro",
            "A",
            "--distro",
            "B",
            "--no-backup",
            "--dry-run",
        ],
        1,
    );
}

#[test]
fn platform_removal_requires_separate_explicit_consent() {
    for extra in [
        "--purge --yes",
        "--purge --all --dry-run",
        "--purge --distro A --dry-run",
        "--all --confirm-platform --dry-run",
        "--purge --new-default A --dry-run",
    ] {
        let mut args = vec!["uninstall", "--json", "--no-backup"];
        args.extend(extra.split_whitespace());
        invoke(&args, 2);
    }
    #[cfg(not(windows))]
    invoke(
        &["uninstall", "--json", "--purge", "--no-backup", "--dry-run"],
        1,
    );
}

#[test]
fn custom_plans_filter_packages_and_do_not_read_identity() {
    for (ids, n, git) in [
        ("none", 3, false),
        ("zsh,eza", 4, false),
        ("ohmyzsh", 5, true),
        ("compose,pnpm", 5, false),
    ] {
        let r = invoke(&["install", "--components", ids, "--dry-run", "--json"], 0);
        let plan = &r["plan"];
        assert_eq!(plan["base"].as_array().unwrap().len(), n);
        assert_eq!(plan["gitIdentityRequired"], git);
        let packages = plan["packages"].as_array().unwrap();
        assert_eq!(packages.iter().any(|s| s == "git"), git);
        assert!(!packages.iter().any(|s| s == "docker-buildx" || s == "vim"));
    }
}
#[test]
fn ambiguous_or_unknown_choices_fail() {
    for args in [
        &[
            "install",
            "--windows-only",
            "--components",
            "git",
            "--dry-run",
            "--json",
        ][..],
        &[
            "install",
            "--profile",
            "base",
            "--components",
            "git",
            "--dry-run",
            "--json",
        ],
        &[
            "install",
            "--components",
            "not-a-package",
            "--dry-run",
            "--json",
        ],
        &[
            "update",
            "--distro",
            "Demo",
            "--component",
            "ohmyzsh",
            "--json",
        ],
    ] {
        invoke(args, 2);
    }
}

#[test]
fn snapshot_source_is_restricted() {
    invoke(
        &[
            "diagnostics",
            "--source-version",
            "3.0.0-alpha.12",
            "--json",
        ],
        2,
    );
    invoke(
        &[
            "diagnostics",
            "--snapshot",
            "--source-version",
            "../other",
            "--json",
        ],
        2,
    );
}

#[test]
fn recovery_requires_explicit_reset_mode() {
    for flags in [
        vec!["recovery", "reset", "--json"],
        vec!["recovery", "reset", "--yes", "--dry-run", "--json"],
    ] {
        invoke(&flags, 2);
    }
}
#[cfg(not(windows))]
#[test]
fn recovery_checks_platform_without_installing() {
    for flags in [
        vec!["recovery", "status", "--json"],
        vec!["recovery", "reset", "--dry-run", "--json"],
        vec!["recovery", "reset", "--yes", "--json"],
    ] {
        assert_eq!(invoke(&flags, 1)["errorCode"], "windows.unsupported");
    }
}

#[test]
fn software_groups_preserve_legacy_ids_and_explain_recommendations() {
    let list = invoke(&["list", "--json"], 0);
    let entries = list["software"].as_array().unwrap();
    let pairs = list["options"].as_array().unwrap();
    assert_eq!(entries.len(), 32);
    assert_eq!(entries.len(), pairs.len());
    for (item, pair) in entries.iter().zip(pairs) {
        assert_eq!(item["id"], pair[0]);
        assert_eq!(item["name"], pair[1]);
        assert!(!item["description"].as_str().unwrap().is_empty());
    }
    for (group, size, recommended) in [("development", 14, 5), ("utilities", 18, 6)] {
        let items = entries.iter().filter(|e| e["group"] == group);
        assert_eq!(items.clone().count(), size);
        assert_eq!(
            items.filter(|e| e["recommended"] == true).count(),
            recommended
        );
    }
}

#[test]
fn agent_upgrade_requires_a_named_instance_and_explicit_approval() {
    for args in [
        &["upgrade-agent", "--distro", "Demo", "--json"][..],
        &["upgrade-agent", "--distro", "../other", "--yes", "--json"],
    ] {
        assert_eq!(invoke(args, 2)["errorCode"], "cli.invalid");
    }
    #[cfg(not(windows))]
    assert_eq!(
        invoke(&["upgrade-agent", "--distro", "Demo", "--yes", "--json"], 1)["errorCode"],
        "windows.unsupported"
    );
}

#[test]
fn apt_source_and_new_account_are_checked_before_deployment() {
    for user in ["debian", "users", "daemon", "docker", "sshd", "www-data"] {
        invoke(&["install", "--dry-run", "--user", user, "--json"], 2);
    }
    let p = invoke(
        &["install", "--dry-run", "--user", "debian-dev", "--json"],
        0,
    );
    assert_eq!(p["plan"]["aptSource"], "ustc");
    assert_eq!(p["plan"]["debianVersion"], "from-instance");
    assert_eq!(
        invoke(
            &["install", "--dry-run", "--apt-source", "official", "--json"],
            0
        )["plan"]["aptSource"],
        "official"
    );
    invoke(
        &["install", "--dry-run", "--apt-source", "unknown", "--json"],
        2,
    );
    invoke(
        &[
            "install",
            "--dry-run",
            "--windows-only",
            "--apt-source",
            "ustc",
            "--json",
        ],
        2,
    );
    invoke(&["doctor", "--network", "--distro", "Demo", "--json"], 2);
}

#[test]
fn distribution_is_independent_of_the_local_name_and_preview_stays_offline() {
    for profile in [
        vec!["--windows-only"],
        vec!["--user", "dev", "--components", "none"],
    ] {
        let mut args = vec!["install", "--dry-run", "--json", "--distro", "Project"];
        args.extend(profile);
        assert_eq!(invoke(&args, 0)["plan"]["distribution"], "Debian");
        args.extend(["--distribution", "Debian-13"]);
        let r = invoke(&args, 0);
        assert_eq!(r["plan"]["distribution"], "Debian-13");
        assert_eq!(r["plan"]["distro"], "Project");
    }
    for name in ["Ubuntu", "Debian/13", "Debian --name X"] {
        let r = invoke(
            &[
                "install",
                "--distribution",
                name,
                "--json",
                "--windows-only",
                "--dry-run",
            ],
            2,
        );
        assert_eq!(r["errorCode"], "cli.invalid");
    }
}

#[cfg(not(windows))]
#[test]
fn snapshot_accepts_current_and_previous_versions_without_reading_windows_files() {
    for version in [
        env!("CARGO_PKG_VERSION"),
        "3.0.0-alpha.18",
        "3.0.0-alpha.19",
        "3.0.0-alpha.20",
        "3.0.0-alpha.21",
        "3.0.0-alpha.22",
        "3.0.0-alpha.23",
        "3.0.0-alpha.24",
        "3.0.0-alpha.25",
        "0.1.0-rc.1",
        "0.1.0-rc.2",
        "3.0.0-alpha.17",
    ] {
        let response = invoke(
            &[
                "diagnostics",
                "--snapshot",
                "--source-version",
                version,
                "--json",
            ],
            1,
        );
        assert_eq!(response["errorCode"], "windows.unsupported");
    }
}

#[test]
fn install_preview_selects_each_download_source_without_writing_settings() {
    let out = invoke(
        &[
            "install",
            "--distro",
            "Demo",
            "--user",
            "dev",
            "--components",
            "pnpm",
            "--fnm-source",
            "github",
            "--node-source",
            "npmmirror",
            "--pnpm-source",
            "tencent",
            "--dry-run",
            "--json",
        ],
        0,
    );
    assert_eq!(
        out["plan"]["downloadSources"],
        serde_json::json!({"fnm":"github","node":"npmmirror","pnpm":"tencent"})
    );
}
#[test]
fn network_rejects_userinfo_without_printing_it() {
    let out = invoke(
        &[
            "network",
            "set",
            "--mode",
            "manual",
            "--address",
            "http://dummy@proxy.example:7654",
            "--yes",
            "--json",
        ],
        1,
    );
    assert_eq!(out["errorCode"], "network.preferences");
    assert!(!out.to_string().contains("dummy") && !out.to_string().contains("proxy.example"));
}

#[test]
fn ssh_keys_requires_a_safe_explicit_target_and_independent_write_confirmation() {
    for args in [
        &["ssh-keys", "--apply", "--yes"][..],
        &["ssh-keys", "--distro", "Demo", "--apply"],
        &["ssh-keys", "--distro", "Demo", "--yes"],
        &["ssh-keys", "--distro", "Demo", "--passphrase-stdin"],
        &[
            "ssh-keys",
            "--distro",
            "Demo",
            "--passphrase",
            "test-invalid-input",
        ],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_wslctl-cli"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(!String::from_utf8_lossy(&out.stderr).contains("test-invalid-input"));
    }
    assert_eq!(
        invoke(
            &[
                "ssh-keys",
                "--distro",
                "docker-desktop",
                "--apply",
                "--yes",
                "--json"
            ],
            1
        )["errorCode"],
        "ssh.input"
    );
    #[cfg(not(windows))]
    assert_eq!(
        invoke(&["ssh-keys", "--distro", "Demo", "--json"], 1)["errorCode"],
        "windows.unsupported"
    );
}

#[test]
fn language_can_precede_or_follow_nested_subcommands_and_defaults_to_english() {
    let help = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_wslctl-cli"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(out.stderr.is_empty());
        String::from_utf8(out.stdout).unwrap()
    };
    let en = help(&["--help"]);
    assert!(en.contains("Usage: wslctl-cli") && en.contains("List components"));
    assert_eq!(en, help(&["--lang=en", "--help"]));
    let zh = help(&["--lang", "zh-CN", "--help"]);
    assert!(zh.contains("wsl 管家") && zh.contains("用法：") && zh.contains("子命令："));
    let nested = help(&["network", "show", "--lang=zh-CN", "--help"]);
    assert!(nested.contains("显示当前账号的网络设置摘要"));
    assert_eq!(
        nested,
        help(&["--lang", "zh-CN", "network", "show", "--help"])
    );
    assert!(help(&["network", "show", "--help"]).contains("Show network settings"));
    for lang in ["--lang=en", "--lang=zh-CN"] {
        let choices = help(&["network", "set", lang, "--help"]);
        assert!(choices.contains("official") && choices.contains("domestic"));
        assert!(!choices.contains("dockerproxy") && !choices.contains("daocloud"));
        assert!(choices.contains(if lang == "--lang=en" {
            "three mirrors"
        } else {
            "三个镜像站"
        }));
    }
    let modes = help(&["network", "set-mode", "--help"]);
    for key in [
        "auto",
        "mirrored",
        "nat",
        "virtioproxy",
        "consomme",
        "none",
        "--dry-run",
        "--yes",
    ] {
        assert!(modes.contains(key), "{modes}");
    }
    assert!(modes.contains("Switch the WSL 2 network mode"));
    assert!(
        help(&["network", "set-mode", "--help", "--lang=zh-CN"]).contains("切换 WSL 2 网络模式")
    );
    let default = help(&["set-default", "--help"]);
    assert!(default.contains("Set the default WSL instance"));
    for flag in ["--distro", "--dry-run", "--yes", "--json"] {
        assert!(default.contains(flag), "{default}");
    }
    assert!(help(&["set-default", "--lang=zh-CN", "--help"]).contains("当前账号的 WSL 默认实例"));
    let cleanup = help(&["cleanup-stale", "--help"]);
    assert!(cleanup.contains("--registration-id") && cleanup.contains("registration GUID"));
    assert!(help(&["cleanup-stale", "--lang=zh-CN", "--help"]).contains("完整注册 GUID"));
}

#[test]
fn language_changes_only_human_readable_parts_of_json() {
    let mut args = vec![
        "install",
        "--distro",
        "Debian-lab",
        "--windows-only",
        "--install-location",
        r"D:\已完成\文档",
        "--dry-run",
        "--json",
    ];
    let en = invoke(&args, 0);
    args.extend(["--lang", "zh-CN"]);
    let zh = invoke(&args, 0);
    assert_ne!(en["plan"]["notices"], zh["plan"]["notices"]);
    assert_ne!(
        en["plan"]["windows"][0]["title"],
        zh["plan"]["windows"][0]["title"]
    );
    assert_eq!(
        en["plan"]["windows"][0]["id"],
        zh["plan"]["windows"][0]["id"]
    );
    for v in [en, zh] {
        assert_eq!(v["plan"]["distro"], "Debian-lab");
        assert_eq!(v["plan"]["installLocation"], r"D:\已完成\文档");
        assert_eq!(v["mode"], "dry-run");
    }
    let en = invoke(&["stop", "--distro", "lab", "--json"], 2);
    let zh = invoke(&["stop", "--lang=zh-CN", "--distro", "lab", "--json"], 2);
    assert_eq!(en["errorCode"], "cli.invalid");
    assert_eq!(en["errorCode"], zh["errorCode"]);
    assert_ne!(en["error"], zh["error"]);
    assert_eq!(
        invoke(&["list", "--lang", "de", "--json"], 2)["errorCode"],
        "cli.invalid"
    );
}

#[test]
fn component_names_follow_the_language_without_changing_ids() {
    let en = invoke(&["list", "--json"], 0);
    let zh = invoke(&["list", "--json", "--lang=zh-CN"], 0);
    assert!(
        !en.to_string()
            .chars()
            .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    );
    for group in ["options", "software"] {
        let items = |v: &Value| {
            v[group]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    if group == "options" {
                        r[0].clone()
                    } else {
                        r["id"].clone()
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(items(&en), items(&zh));
        assert!(zh[group].to_string().contains("Zsh 自动建议"));
        assert!(en[group].to_string().contains("Zsh autosuggestions"));
    }
}

#[test]
fn accounts_require_explicit_id_and_protect_secrets_and_destructive_operations() {
    for args in [
        &[
            "accounts", "password", "--distro", "Demo", "--uid", "1000", "--yes",
        ][..],
        &[
            "accounts",
            "password",
            "--distro",
            "Demo",
            "--uid",
            "1000",
            "--password",
            "test-invalid-input",
        ],
        &[
            "accounts",
            "delete",
            "--distro",
            "Demo",
            "--uid",
            "0",
            "--confirm-user",
            "root",
            "--yes",
        ],
        &[
            "accounts",
            "shell",
            "--distro",
            "Demo",
            "--uid",
            "0",
            "--shell",
            "/bin/bash",
        ],
        &[
            "accounts", "delete", "--distro", "Demo", "--uid", "1010", "--yes",
        ],
        &[
            "accounts", "ssh", "--distro", "Demo", "--port", "0", "--yes",
        ],
        &["ssh-keys", "--distro", "Demo", "--root", "--uid", "1000"],
        &[
            "ssh-keys", "--distro", "Demo", "--clear", "--rotate", "--yes",
        ],
        &["ssh-keys", "--distro", "Demo", "--delete-files", "--yes"],
        &["ssh-keys", "--distro", "Demo", "--bind", "a.pub"],
        &[
            "ssh-keys",
            "--distro",
            "Demo",
            "--clear",
            "--passphrase-stdin",
            "--yes",
        ],
    ] {
        let mut args = args.to_vec();
        args.push("--json");
        let receipt = invoke(&args, 2);
        assert_eq!(receipt["errorCode"], "cli.invalid");
        assert!(!receipt.to_string().contains("test-invalid-input"));
    }
    #[cfg(not(windows))]
    for args in [
        &["accounts", "list", "--distro", "Demo", "--json"][..],
        &[
            "accounts",
            "ssh",
            "--distro",
            "Demo",
            "--port",
            "2223",
            "--dry-run",
            "--json",
        ],
        &[
            "accounts",
            "create",
            "--distro",
            "Demo",
            "--user",
            "dev",
            "--shell",
            "/bin/bash",
            "--dry-run",
            "--json",
        ],
        &[
            "ssh-keys", "--distro", "Demo", "--uid", "1001", "--rotate", "--yes", "--json",
        ],
    ] {
        assert_eq!(invoke(args, 1)["errorCode"], "windows.unsupported");
    }
}

#[test]
fn network_mode_switch_requires_consent_and_verification_requires_one_target() {
    #[cfg(not(windows))]
    for mode in [
        "auto",
        "mirrored",
        "nat",
        "virtioproxy",
        "consomme",
        "none",
        "bridged",
    ] {
        let args = ["network", "set-mode", "--mode", mode, "--dry-run", "--json"];
        assert_eq!(invoke(&args, 1)["errorCode"], "network.mode-required");
    }
    for options in [
        &["set-nat"][..],
        &["set-nat", "--yes", "--dry-run"],
        &["set-mode", "--yes"],
        &["set-mode", "--mode", "mirrored"],
        &["set-mode", "--mode", "auto", "--dry-run", "--yes"],
        &["set-mode", "--mode", "other", "--dry-run"],
        &["verify-mode"],
        &["verify-mode", "--distro", ""],
        &["verify-mode", "--distro", "A", "--distro", "B"],
        &["verify-nat"],
        &["verify-nat", "--distro", "A", "--distro", "B"],
    ] {
        let mut args = vec!["network", "--json"];
        args.extend_from_slice(options);
        assert_eq!(invoke(&args, 2)["errorCode"], "cli.invalid");
    }
}
