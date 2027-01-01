//! Presentation state only. Operations and safety checks remain in the management engine.
use wslctl_windows::progress::Event;
#[derive(Default)]
pub(super) struct Task {
    pub rows: Vec<(String, &'static str)>,
    pub current: String,
    pub units: String,
    pub fraction: f32,
    pub stage: &'static str,
}
impl Task {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Targets(names) => {
                self.rows = names.into_iter().map(|name| (name, "等待处理")).collect()
            }
            Event::Work {
                completed,
                total,
                item,
                label,
            } => {
                self.stage = label;
                if total > 0 {
                    self.fraction = self
                        .fraction
                        .max((completed as f32 / total as f32).min(0.99));
                    self.units = format!("已处理 {completed} / {total} 步");
                }
                let count = self.rows.len();
                self.current = String::new();
                if let Some(index) = item
                    && let Some((name, status)) = self.rows.get_mut(index)
                {
                    *status = "处理中";
                    self.current = format!("实例 {} / {count}    {name}", index + 1);
                }
            }
            Event::Item { index, status } => {
                if let Some(row) = self.rows.get_mut(index) {
                    row.1 = status;
                }
            }
            Event::Stage(label) => self.stage = label,
            _ => (),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_tracks_instance_order_and_reserves_completion() {
        let mut t = Task::default();
        t.apply(Event::Targets(vec!["测试".into(), "Ubuntu".into()]));
        t.apply(Event::Work {
            completed: 1,
            total: 4,
            item: Some(0),
            label: "校验",
        });
        assert!(t.current.contains("测试"));
        assert_eq!(t.fraction, 0.25);
        t.apply(Event::Item {
            index: 0,
            status: "已备份",
        });
        t.apply(Event::Work {
            completed: 2,
            total: 4,
            item: Some(1),
            label: "校验",
        });
        assert_eq!(t.rows[0].1, "已备份");
        assert_eq!(t.rows[1].1, "处理中");
        t.apply(Event::Work {
            completed: 4,
            total: 4,
            item: None,
            label: "系统组件",
        });
        assert!(t.current.is_empty() && t.fraction < 1.);
        assert_eq!(Task::default().fraction, 0.);
    }
    #[test]
    fn unknown_duration_does_not_invent_progress() {
        let mut t = Task::default();
        t.apply(Event::Stage("导入"));
        assert_eq!(t.fraction, 0.);
        assert!(t.units.is_empty());
    }
}

#[derive(Default)]
pub(super) struct InstallClock {
    since: u64,
    last: u64,
}
impl InstallClock {
    pub fn observe(&mut self, event: &Event, seconds: u64) {
        match event {
            Event::Stage(_)
            | Event::Component { .. }
            | Event::Detail { .. }
            | Event::AptPackages { .. } => {
                self.since = seconds;
                self.last = seconds;
            }
            Event::Download { .. } | Event::Attempt(_) => self.last = seconds,
            _ => (),
        }
    }
    pub fn display(&self, seconds: u64) -> (String, bool) {
        let age = seconds.saturating_sub(self.last);
        let duration = seconds.saturating_sub(self.since);
        let text = if age >= 300 {
            format!(
                "本步骤已用 {duration} 秒，已有 {} 分钟无新进度。请导出报告，勿重复安装或强制结束进程。",
                age / 60
            )
        } else if age >= 60 {
            format!(
                "本步骤已用 {duration} 秒，{age} 秒无新进度。可先导出报告，检查是否有待确认的窗口。"
            )
        } else {
            format!("本步骤已用 {duration} 秒，上次进度更新在 {age} 秒前。")
        };
        (text, age >= 60)
    }
}
#[test]
fn waiting_does_not_fake_progress() {
    let mut c = InstallClock::default();
    c.observe(&Event::Stage("test"), 20);
    c.observe(&Event::Waiting { seconds: 300 }, 320);
    assert!(c.display(320).0.contains("5 分钟"));
    c.observe(
        &Event::Download {
            received: 1,
            total: None,
        },
        321,
    );
    assert!(!c.display(322).1);
    assert!(c.display(322).0.contains("302 秒"));
    c.observe(
        &Event::Component {
            index: 1,
            check: true,
        },
        323,
    );
    assert!(!c.display(382).1);
    assert!(c.display(383).1);
}

/// Only an explicit component/report event can mark a component verified.
/// Re-entering a stage updates its row, keeping retries and long logs bounded.
#[derive(Default)]
pub(super) struct InstallSteps {
    pub rows: Vec<(&'static str, &'static str)>,
    before_rollback: Option<&'static str>,
    recent: Option<&'static str>,
    active: Option<&'static str>,
    package_plan: std::collections::BTreeSet<String>,
    installed: std::collections::BTreeSet<&'static str>,
    samples: std::collections::VecDeque<(u64, u64)>,
    rate: Option<String>,
    fnm_started: Option<u64>,
    last_transfer: Option<(u64, Option<u64>)>,
    last_growth: u64,
}
const IDS: [&str; 8] = ["apt", "user", "wsl", "git", "zsh", "ssh", "docker", "fnm"];
impl InstallSteps {
    fn put(&mut self, name: &'static str, status: &'static str) {
        self.rows.retain(|(n, _)| *n != name);
        self.rows.insert(0, (name, status));
    }
    fn next(&mut self) {
        if let Some(prev) = self.recent.take() {
            self.put(prev, "已执行");
        }
    }
    pub fn package_count(&self) -> Option<String> {
        let total = self.package_plan.len();
        let count = self
            .package_plan
            .iter()
            .filter(|n| self.installed.contains(n.as_str()))
            .count();
        (total > 0).then(|| format!("已安装软件包 {count} / {total}"))
    }
    pub fn can_switch(&self, ms: u64) -> bool {
        self.fnm_started
            .is_some_and(|start| ms.saturating_sub(start) >= 100_000)
    }
    pub fn stalled(&self, ms: u64) -> Option<Event> {
        let (received, total) = self.last_transfer?;
        (ms.saturating_sub(self.last_growth) >= 3000 && total != Some(received))
            .then_some(Event::Download { received, total })
    }
    fn reset_samples(&mut self) {
        self.samples.clear();
        self.rate = None;
        self.last_transfer = None;
    }
    pub fn observe(&mut self, event: &Event, ms: u64) -> Option<String> {
        if matches!(
            event,
            Event::Stage(_)
                | Event::Detail { .. }
                | Event::AptPackages { .. }
                | Event::Component { .. }
                | Event::Attempt(_)
                | Event::Plan(_)
        ) {
            self.reset_samples();
            self.fnm_started = matches!(
                event,
                Event::Detail {
                    id: "fnm-download",
                    ..
                }
            )
            .then_some(ms);
        }
        use wslctl_windows::progress::{detail_label, pending_package};
        match *event {
            Event::Stage(name) => {
                let stage = wslctl_windows::i18n::id(name);
                if stage == "reports.waiting-for-wsl-setup-method"
                    && let Some(previous) = self.recent.take()
                {
                    self.put(previous, "失败");
                }
                self.next();
                if matches!(
                    stage,
                    "reports.stable-wsl-installed-skip-update" | "reports.reuse-local-wsl-runtime"
                ) {
                    self.put("更新 WSL 运行时", "已跳过");
                    return None;
                }
                self.recent = Some(name);
                self.put(name, "进行中");
                if stage == "reports.git-pending" {
                    self.put(detail_label("git"), "已暂缓");
                    self.active = None;
                }
            }
            Event::Plan(ref ids) => {
                for &id in ids {
                    if let Some(key) = IDS.get(id as usize) {
                        let label = detail_label(key);
                        if !self.rows.iter().any(|(name, _)| *name == label) {
                            self.rows.push((label, "待执行"));
                        }
                    }
                }
            }
            Event::Component { index, check } => {
                self.next();
                let name = detail_label(IDS.get(index)?);
                self.active = Some(name);
                self.put(name, if check { "核验中" } else { "配置中" });
            }
            Event::AptPlan(ref packages) => {
                self.package_plan = packages.iter().cloned().collect();
                self.rows.retain(|(n, s)| {
                    *s != "待执行"
                        || pending_package(n).is_none_or(|p| self.package_plan.contains(p))
                });
                for p in packages {
                    if let Some(label) = wslctl_windows::progress::package_label(p)
                        && !self.installed.contains(p.as_str())
                        && !self.rows.iter().any(|(n, _)| *n == label)
                    {
                        self.rows.push((label, "待执行"));
                    }
                }
            }
            Event::AptPackages { stage, ref names } => {
                self.next();
                let status = wslctl_windows::progress::apt_stage(stage);
                for pkg in names {
                    if let Some(label) = wslctl_windows::progress::package_label(pkg) {
                        self.put(label, status);
                    }
                }
            }
            Event::Detail { id, status } => {
                if id == "apt-rollback" {
                    self.before_rollback = self.recent;
                }
                self.next();
                let name = detail_label(id);
                match status {
                    "done" | "verified" => {
                        self.put(
                            name,
                            if status == "verified" {
                                "已核验"
                            } else {
                                "已完成"
                            },
                        );
                        if self.active == Some(name) {
                            self.active = None;
                        }
                    }
                    _ if id.starts_with("installed-") => {
                        if let Some((_, package)) = id.split_once('-') {
                            self.installed.insert(package);
                            self.rows
                                .retain(|(n, _)| pending_package(n) != Some(package));
                        }
                        self.put(name, "已安装");
                    }
                    _ => {
                        self.recent = Some(name);
                        self.put(name, "进行中");
                    }
                }
            }
            Event::AptFailure(ref result) => {
                if let Some(label) = result
                    .failed_package
                    .as_deref()
                    .and_then(wslctl_windows::progress::package_label)
                {
                    self.put(label, "失败");
                }
                if self.recent.and_then(pending_package).is_some()
                    && result.failed_package.is_none()
                {
                    self.next();
                }
                if self.before_rollback.and_then(pending_package).is_some()
                    && result.failed_package.is_none()
                {
                    self.before_rollback = None;
                }
            }
            Event::Download { received, total } => {
                if self.last_transfer.is_some_and(|(n, _)| received < n) {
                    self.reset_samples();
                }
                if self.last_transfer.is_none_or(|(n, _)| received != n) {
                    self.last_growth = ms;
                }
                self.last_transfer = Some((received, total));
                if self
                    .samples
                    .back()
                    .is_some_and(|(t, _)| ms.saturating_sub(*t) < 500 && total != Some(received))
                {
                    return self.rate.clone();
                }
                while self.samples.len() > 1 && ms.saturating_sub(self.samples[0].0) > 3000 {
                    self.samples.pop_front();
                }
                if let Some(&(then, bytes)) = self.samples.front() {
                    let delta = ms.saturating_sub(then);
                    if delta >= 500 {
                        let speed = received.saturating_sub(bytes) as f64 * 1000. / delta as f64;
                        let mut text = if speed >= 1048576. {
                            format!("{:.2} MiB/s", speed / 1048576.)
                        } else if speed > 0. {
                            format!("{:.1} KiB/s", speed / 1024.)
                        } else {
                            "0 KiB/s".to_owned()
                        };
                        if let Some(size) = total.filter(|s| *s > received && speed > 0.) {
                            let seconds = ((size - received) as f64 / speed).ceil() as u64;
                            text.push_str(&format!(" · 约 {}:{:02}", seconds / 60, seconds % 60));
                        }
                        self.rate = Some(text);
                    }
                }
                self.samples.push_back((ms, received));
                return self.rate.clone();
            }
            _ => (),
        }
        None
    }
    pub fn restored(&mut self) {
        if self.recent == Some(wslctl_windows::progress::detail_label("apt-rollback")) {
            self.next();
            self.recent = self.before_rollback.take();
        }
    }
    pub fn finish(&mut self, state: &'static str) {
        if let Some(name) = self.active.take() {
            self.put(name, state);
        }
        if let Some(name) = self.recent.take() {
            self.put(name, state);
        }
    }
}
#[test]
fn only_confirmed_components_count_as_verified() {
    let mut steps = InstallSteps::default();
    steps.observe(&Event::Plan(vec![0, 1, 2, 3]), 0);
    steps.observe(
        &Event::Component {
            index: 0,
            check: false,
        },
        1,
    );
    steps.observe(
        &Event::Detail {
            id: "apt",
            status: "done",
        },
        2,
    );
    steps.observe(
        &Event::Component {
            index: 1,
            check: true,
        },
        3,
    );
    steps.observe(
        &Event::Detail {
            id: "user",
            status: "verified",
        },
        4,
    );
    steps.observe(
        &Event::Component {
            index: 3,
            check: false,
        },
        5,
    );
    steps.observe(
        &Event::Detail {
            id: "apt-fetch",
            status: "detail",
        },
        6,
    );
    steps.finish("失败");
    assert_eq!(
        steps.rows.iter().map(|r| r.1).collect::<Vec<_>>(),
        ["失败", "失败", "已核验", "已完成", "待执行"]
    );
    steps.observe(&Event::Stage("Git 待补装"), 7);
    assert!(steps.rows.contains(&("Git", "已暂缓")));
    let event = |received| Event::Download {
        received,
        total: None,
    };
    assert!(steps.observe(&event(0), 0).is_none());
    assert_eq!(steps.observe(&event(1048576), 1000).unwrap(), "1.00 MiB/s");
    assert_eq!(
        steps
            .observe(
                &Event::Download {
                    received: 2 << 20,
                    total: Some(64 << 20)
                },
                2000
            )
            .unwrap(),
        "1.00 MiB/s · 约 1:02"
    );
    steps.observe(&Event::Attempt(2), 2010);
    assert!(steps.observe(&event(42), 2000).is_none());
}

#[test]
fn progress_preserves_failed_repository_and_distinguishes_skips() {
    let mut steps = InstallSteps::default();
    steps.observe(&Event::Stage("WSL 已是稳定版，跳过更新"), 0);
    for id in ["apt-security", "apt-rollback"] {
        steps.observe(
            &Event::Detail {
                id,
                status: "detail",
            },
            1,
        );
    }
    steps.restored();
    steps.finish("失败");
    assert_eq!(
        steps.rows,
        [
            ("检查 Debian 安全仓库", "失败"),
            ("恢复原 APT 软件源", "已执行"),
            ("更新 WSL 运行时", "已跳过")
        ]
    );
}

#[test]
fn slow_downloads_can_switch_without_stopping_or_faking_a_total() {
    let mut s = InstallSteps::default();
    s.observe(
        &Event::Detail {
            id: "fnm-download",
            status: "detail",
        },
        0,
    );
    let progress = |received| Event::Download {
        received,
        total: None,
    };
    s.observe(&progress(0), 0);
    assert_eq!(s.observe(&progress(1024), 1000).unwrap(), "1.0 KiB/s");
    assert!(!s.can_switch(99999));
    assert!(s.can_switch(100000));
    assert!(s.stalled(3999).is_none());
    assert!(s.stalled(4000).is_some());
    s.observe(
        &Event::Detail {
            id: "fnm-verify",
            status: "detail",
        },
        101000,
    );
    assert!(!s.can_switch(101001));
    assert!(s.stalled(105000).is_none());
}

#[test]
fn package_stages_keep_a_single_row_and_only_count_verified_installs() {
    let mut steps = InstallSteps::default();
    steps.observe(&Event::AptPlan(vec!["htop".into(), "curl".into()]), 0);
    for stage in ["apt-fetch", "apt-error", "apt-deferred"] {
        steps.observe(
            &Event::AptPackages {
                stage,
                names: vec!["htop"],
            },
            100,
        );
    }
    assert_eq!(steps.rows.len(), 2);
    assert_eq!(steps.rows[0].1, "已暂缓");
    assert_eq!(steps.package_count().as_deref(), Some("已安装软件包 0 / 2"));
    steps.observe(
        &Event::AptPackages {
            stage: "apt-unpack",
            names: vec!["curl"],
        },
        200,
    );
    steps.observe(
        &Event::Detail {
            id: "installed-curl",
            status: "detail",
        },
        220,
    );
    assert_eq!(steps.rows.len(), 2);
    assert_eq!(steps.package_count().as_deref(), Some("已安装软件包 1 / 2"));
    steps.observe(&Event::AptPlan(vec!["curl".into()]), 225);
    assert_eq!(steps.package_count().as_deref(), Some("已安装软件包 1 / 1"));
}
