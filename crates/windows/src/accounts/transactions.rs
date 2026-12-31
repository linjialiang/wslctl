//! Durable, per-UID public-key intent. Retain both grants while switching the
//! host identity. Only forget an old grant after the guest verifies revocation.
use crate::{Failure, Result, ssh::material::CONFLICT};
use serde::{Deserialize, Serialize};

pub(crate) const RETRY: Failure = Failure::new(
    "accounts",
    "accounts.retry",
    "密钥变更未完成。请刷新后重试上次操作，沿用原密钥及口令，或清除受管授权。",
);
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Managed {
    pub scope: String,
    pub name: String,
    pub home: String,
    pub uid: u32,
    pub inode: String,
    // The Linux helper only removes exact, tool-marked lines.
    pub added: Vec<String>,
    pub external: Option<(String, String)>,
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pending {
    pub public: String,
    pub target: Target,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) enum Target {
    Local,
    External(String),
    Rotate(Option<Swap>),
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Swap {
    pub token: u64,
    pub old: String,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Staged,
    BetweenRenames,
    Switched,
}

impl Pending {
    pub fn phase(
        &self,
        current: Option<&str>,
        next: Option<&str>,
        previous: Option<&str>,
    ) -> Result<Phase> {
        let Target::Rotate(Some(s)) = &self.target else {
            return Err(CONFLICT);
        };
        let old = Some(s.old.as_str());
        let new = Some(self.public.as_str());
        if old == new {
            return Err(CONFLICT);
        }
        match (current, next, previous) {
            (k, n, None) if k == old && n == new => Ok(Phase::Staged),
            (None, n, p) if n == new && p == old => Ok(Phase::BetweenRenames),
            (k, None, p) if k == new && p == old => Ok(Phase::Switched),
            _ => Err(CONFLICT),
        }
    }
}

impl Managed {
    /// This state must be persisted before invoking the guest. A timeout can
    /// mean the new authorized_keys line has already been written.
    pub fn begin(&mut self, pending: Pending, present: bool) -> Result<()> {
        if self.pending.as_ref().is_some_and(|p| p != &pending) {
            return Err(RETRY);
        }
        if !present && !self.added.contains(&pending.public) {
            self.added.push(pending.public.clone());
        }
        self.pending = Some(pending);
        Ok(())
    }

    /// The caller must have verified the new authorization and published the
    /// alias before finishing. On failure old ownership remains fully retryable.
    pub fn finish(&mut self, mut revoke: impl FnMut(&str) -> Result<()>) -> Result<()> {
        let pending = self.pending.as_ref().ok_or(CONFLICT)?;
        if matches!(pending.target, Target::Rotate(_)) {
            for old in &self.added {
                if *old != pending.public {
                    revoke(old)?;
                }
            }
            self.added.retain(|v| v == &pending.public);
        }
        self.pending = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rotation() -> Pending {
        Pending {
            public: "new".into(),
            target: Target::Rotate(Some(Swap {
                token: 2,
                old: "old".into(),
            })),
        }
    }

    #[test]
    fn resume_before_between_and_after_renames_requires_matching_both_keys() {
        let r = rotation();
        assert_eq!(
            r.phase(Some("old"), Some("new"), None).unwrap(),
            Phase::Staged
        );
        assert_eq!(
            r.phase(None, Some("new"), Some("old")).unwrap(),
            Phase::BetweenRenames
        );
        assert_eq!(
            r.phase(Some("new"), None, Some("old")).unwrap(),
            Phase::Switched
        );
        assert!(r.phase(Some("unknown"), None, Some("old")).is_err());
        assert!(r.phase(None, Some("new"), None).is_err());
        assert!(r.phase(Some("new"), Some("new"), Some("old")).is_err());
    }

    #[test]
    fn lost_grant_reply_and_interrupted_revocation_preserve_ownership() {
        let legacy = r#"{"scope":"s","uid":1000,"name":"u","home":"/home/u","inode":"i","added":["old","other"],"external":null,"port":22}"#;
        let mut m: Managed = serde_json::from_str(legacy).unwrap();
        m.begin(rotation(), false).unwrap();
        let mut resumed: Managed =
            serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        resumed.begin(rotation(), true).unwrap();
        assert_eq!(resumed.added, ["old", "other", "new"]);
        assert!(
            resumed
                .begin(
                    Pending {
                        target: Target::Local,
                        public: "replacement".into()
                    },
                    false
                )
                .is_err()
        );
        assert!(
            resumed
                .finish(|key| if key == "other" {
                    Err(CONFLICT)
                } else {
                    Ok(())
                })
                .is_err()
        );
        assert!(resumed.pending.is_some());
        let mut revoked = vec![];
        resumed
            .finish(|k| {
                revoked.push(k.to_owned());
                Ok(())
            })
            .unwrap();
        assert_eq!(revoked, ["old", "other"]);
        assert_eq!(resumed.added, ["new"]);
        assert!(resumed.pending.is_none());
    }

    #[test]
    fn existing_manual_authorization_is_never_adopted() {
        let mut m = Managed::default();
        m.begin(
            Pending {
                target: Target::External("external.pub".into()),
                public: "external".into(),
            },
            true,
        )
        .unwrap();
        m.finish(|_| panic!("foreign key")).unwrap();
        assert!(m.added.is_empty());
    }
}
