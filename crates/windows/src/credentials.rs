//! A separate, short-lived handoff between installation and account provisioning.
//! Never put passwords into Job, Task, CLI JSON, receipts, or the diagnostic channel.
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

#[cfg(all(windows, target_arch = "x86_64"))]
mod platform;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use platform::*;
mod provision;
pub use provision::{CREATE_INTERRUPTED, default_shell, provision};

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub instance: String,
    pub location: String,
    pub distribution: String,
    pub native: bool,
    pub primary: String,
    pub extra: Vec<String>,
    pub port: Option<u16>,
    pub root_password: bool,
    pub minimal: bool,
    pub registration: String,
    /// The guest may have created this user before we could seal its UID and home.
    #[serde(default)]
    pub creating: Option<String>,
    pub rows: Vec<Row>,
    pub ready: bool,
    pub ssh_ready: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub user: String,
    pub uid: u32,
    pub shell: String,
    pub home: String,
    pub password: String,
    pub applied: bool,
    pub status: String,
    pub private: String,
    pub public: String,
    pub login: String,
}

impl Drop for Row {
    fn drop(&mut self) {
        self.password.zeroize()
    }
}

impl Row {
    pub fn new(user: &str, uid: u32) -> Self {
        let mut row = Self::default();
        row.user.push_str(user);
        row.uid = uid;
        row
    }

    pub fn shown_password(&self) -> &str {
        if self.applied { &self.password } else { "" }
    }
}

fn cell(out: &mut String, value: &str) {
    // Quoting alone does not prevent formulas. Encode unsafe prefixes reversibly.
    out.push('"');
    if value
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        || value.starts_with(['\t', '\r', '\n'])
        || value.starts_with("base64:")
    {
        use base64::{Engine, engine::general_purpose::STANDARD};
        out.push_str("base64:");
        STANDARD.encode_string(value.as_bytes(), out);
    } else {
        for c in value.chars() {
            if c == '"' {
                out.push('"');
            }
            out.push(c);
        }
    }
    out.push('"');
}

impl Setup {
    pub fn interrupted_user(&self) -> Option<&str> {
        self.creating
            .as_deref()
            .filter(|name| self.rows.iter().any(|r| r.user == *name))
    }

    pub fn csv(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::from(
            "\u{feff}Distribution,Instance,User,UID,Password,PasswordStatus,Shell,Port,Alias,Login,PublicKeyPath,PrivateKeyPath\r\n",
        ));
        for row in &self.rows {
            for (n, v) in [
                self.distribution.as_str(),
                &self.instance,
                &row.user,
                &row.uid.to_string(),
                row.shown_password(),
                &row.status,
                &row.shell,
                &self.port.map(|p| p.to_string()).unwrap_or_default(),
                row.login.strip_prefix("ssh ").unwrap_or_default(),
                &row.login,
                &row.public,
                &row.private,
            ]
            .iter()
            .enumerate()
            {
                if n > 0 {
                    out.push(',');
                }
                cell(&mut out, v);
            }
            out.push_str("\r\n");
        }
        out
    }
    pub fn text(&self) -> Zeroizing<String> {
        use std::fmt::Write;
        let mut out = Zeroizing::new(format!(
            "{}  ·  {}  ·  WSL 2\r\n",
            self.distribution, self.instance
        ));
        if let Some(p) = self.port {
            let _ = write!(out, "SSH  {p}\r\n");
        }
        for r in &self.rows {
            let _ = write!(
                out,
                "\r\n{}  ·  UID {}  ·  {}\r\nPassword  {}\r\n{}\r\n{}\r\n{}\r\n",
                r.user,
                r.uid,
                r.shell,
                if r.applied {
                    r.shown_password()
                } else {
                    &r.status
                },
                r.public,
                r.private,
                r.login
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipt_exports_only_applied_values_and_escapes_spreadsheet_cells() {
        let mut setup = Setup {
            distribution: "Debian".into(),
            instance: "dev".into(),
            rows: vec![Row {
                user: "dev".into(),
                uid: 1000,
                password: "secret,+1".into(),
                private: "C:\\临时\\key".into(),
                login: "ssh dev-dev".into(),
                shell: String::new(),
                home: String::new(),
                status: String::new(),
                public: String::new(),
                applied: false,
            }],
            ..Setup::default()
        };
        assert!(!setup.csv().contains("secret"));
        assert!(!setup.text().contains("secret"));
        setup.rows[0].applied = true;
        let csv = setup.csv();
        assert!(
            csv.starts_with('\u{feff}')
                && csv.contains("\"secret,+1\"")
                && csv.contains("\"dev-dev\"")
                && csv.contains("临时")
        );
        for risk in ["=1", "+1", "  @1", "＝1", "\rfoo", "base64:123"] {
            let mut v = String::new();
            cell(&mut v, risk);
            assert!(v.starts_with("\"base64:"));
        }
        let mut s = String::new();
        cell(&mut s, "a\"b");
        assert_eq!(s, "\"a\"\"b\"");
    }
}
