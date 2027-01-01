//! Local checks are only a first pass. The guest must also check NSS and /home.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AptSource {
    /// Existing instances and import-only jobs do not implicitly change APT.
    #[default]
    Keep,
    Ustc,
    Official,
    Tuna,
    Aliyun,
    Tencent,
    Huawei,
}
impl AptSource {
    pub const ONLINE: [Self; 6] = [
        Self::Ustc,
        Self::Official,
        Self::Tuna,
        Self::Aliyun,
        Self::Tencent,
        Self::Huawei,
    ];
    pub const fn hosts(self) -> Option<(&'static str, &'static str)> {
        let host = match self {
            Self::Keep => return None,
            Self::Official => return Some(("deb.debian.org", "security.debian.org")),
            Self::Ustc => "mirrors.ustc.edu.cn",
            Self::Tuna => "mirrors.tuna.tsinghua.edu.cn",
            Self::Aliyun => "mirrors.aliyun.com",
            Self::Tencent => "mirrors.cloud.tencent.com",
            Self::Huawei => "repo.huaweicloud.com",
        };
        Some((host, host))
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ONLINE.into_iter().find(|v| v.id() == id)
    }
    pub fn choice(self) -> i32 {
        Self::ONLINE
            .iter()
            .position(|v| *v == self)
            .unwrap_or(Self::ONLINE.len()) as i32
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Ustc => "ustc",
            Self::Official => "official",
            Self::Tuna => "tuna",
            Self::Aliyun => "aliyun",
            Self::Tencent => "tencent",
            Self::Huawei => "huawei",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Keep => "保留实例现有源",
            Self::Ustc => "中国科学技术大学镜像源",
            Self::Official => "Debian 官方源",
            Self::Tuna => "清华大学镜像源",
            Self::Aliyun => "阿里云镜像源",
            Self::Tencent => "腾讯云镜像源",
            Self::Huawei => "华为云镜像源",
        }
    }
}

pub fn validate_user_syntax(name: &str) -> Result<(), &'static str> {
    if !(1..=32).contains(&name.len())
        || !name.as_bytes()[0].is_ascii_lowercase()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
    {
        return Err("用户名须以小写字母开头，仅限小写字母、数字、连字符和下划线，最多 32 位");
    }
    if name == "root" {
        return Err("root 是系统管理账号，请使用其他用户名，例如 dev");
    }
    Ok(())
}

/// Debian base-passwd users and groups, service accounts and wslctl-reserved names.
/// Do not apply new reservations retroactively to users on verified receipts.
pub fn validate_new_user(name: &str) -> Result<(), &'static str> {
    validate_user_syntax(name)?;
    if name == "debian" {
        return Err("debian 是安装工具保留名，请使用其他用户名，例如 dev");
    }
    const RESERVED: &str = "daemon bin sys sync games man lp mail news uucp proxy www-data backup list irc gnats nobody nogroup \
        adm tty disk kmem dialout fax voice cdrom floppy tape sudo audio dip operator src shadow utmp video sasl plugdev staff users \
        messagebus systemd-network systemd-resolve systemd-timesync systemd-coredump systemd-oom ssh sshd docker dockerroot \
        render input kvm netdev crontab polkitd ssl-cert systemd-journal";
    if RESERVED.split_ascii_whitespace().any(|s| s == name) {
        return Err("此名称由 Debian 系统账号、用户组或服务保留，请换用其他用户名");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_only_new_users_against_reservations() {
        for name in [
            "",
            "-a",
            "a b",
            "a.b",
            "大",
            "A",
            "_apt",
            "root",
            "debian",
            "users",
            "www-data",
            "docker",
            "systemd-network",
            "nobody",
            "tty",
            "sudo",
            "daemon",
            "sshd",
            &"a".repeat(33),
        ] {
            assert!(validate_new_user(name).is_err(), "{name}");
        }
        for name in ["dev", "alex_3", "user-00", "debian-dev", &"b".repeat(32)] {
            assert!(validate_new_user(name).is_ok());
        }
        assert!(validate_user_syntax("debian").is_ok());
        assert!(validate_user_syntax("root").is_err());
        assert_eq!(AptSource::default().id(), "keep");
    }
}
