//! The online list belongs to one WSL invocation in the elevated worker.
//! A response is an index into that list, never a command line or a name
//! supplied by the UI.
use super::Wizard;
use slint::{ComponentHandle, ModelRc, SharedString};

pub(super) fn clear(ui: &Wizard) {
    ui.set_choosing_distribution(false);
    ui.on_answer_distribution(|_| {});
    ui.set_distribution_options(ModelRc::default());
    ui.set_distribution_guidance(SharedString::default());
    ui.set_distribution_placeholder(false);
    ui.set_distribution_index(0);
}

pub(super) fn show(
    ui: &Wizard,
    names: &[String],
    previous: Option<&str>,
    [major, minor, patch]: [u32; 3],
    answer: impl Fn(Option<usize>) + 'static,
) {
    if ui.get_page() != 1 || !ui.get_administrator() || ui.get_pausing() || names.is_empty() {
        return;
    }
    let preferred = previous.unwrap_or("Debian");
    let initial = names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(preferred))
        .or_else(|| (previous.is_none() && names.len() == 1).then_some(0));
    // ComboBox resets to index zero on a model change. Keep a mapping back
    // to the original list so that refresh cannot select a different name.
    let mut order: Vec<_> = (0..names.len()).map(Some).collect();
    if let Some(index) = initial {
        order[..=index].rotate_right(1);
    } else {
        order.insert(0, None);
    }
    let placeholder = if ui.get_chinese() {
        "请选择发行版…"
    } else {
        "Choose a distribution…"
    };
    let rows: Vec<SharedString> = order
        .iter()
        .map(|i| i.map_or(placeholder, |i| names[i].as_str()).into())
        .collect();
    let hint = match (previous, initial) {
        (Some(old), None) => format!("本次未找到上次选择的 {old}。请刷新列表或重新选择。"),
        (Some(_), Some(_)) => "已选中上次确认的发行版。请核对后继续。".to_owned(),
        _ => "请选择要安装的发行版。确认后开始下载并注册。".to_owned(),
    };
    ui.invoke_poll();
    ui.set_distribution_options(ModelRc::from(rows.as_slice()));
    ui.set_distribution_index(0);
    ui.set_distribution_placeholder(initial.is_none());
    ui.set_distribution_guidance(
        format!(
            "WSL {major}.{minor}.{patch} 已就绪。微软在线列表中有 {} 个 Debian 选项。\n{hint}",
            names.len()
        )
        .into(),
    );
    let weak = ui.as_weak();
    ui.on_answer_distribution(move |refresh| {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_choosing_distribution() || ui.get_page() != 1 || ui.get_pausing() {
            return;
        }
        let selected = if refresh {
            None
        } else {
            let Some(&Some(index)) = order.get(ui.get_distribution_index() as usize) else {
                return;
            };
            Some(index)
        };
        ui.set_choosing_distribution(false);
        ui.set_status(
            if refresh {
                "正在刷新在线列表…"
            } else {
                "正在核对安装目标…"
            }
            .into(),
        );
        answer(selected);
    });
    ui.set_choosing_distribution(true);
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn choose(
    ui: &slint::Weak<Wizard>,
    names: &[String],
    previous: Option<&str>,
    runtime: [u32; 3],
) -> wslctl_windows::Result<wslctl_windows::wizard::DistributionChoice> {
    use std::{sync::mpsc, time::Duration};
    use wslctl_windows::wizard::{DistributionChoice, checkpoint};
    let unavailable = wslctl_windows::Failure::new(
        "import",
        "windows.wsl-online-choice",
        "未能确认 Debian 发行版。请保留任务并重新查询。",
    );
    checkpoint()?;
    let (send, receive) = mpsc::channel();
    let names = names.to_vec();
    let previous = previous.map(str::to_owned);
    ui.upgrade_in_event_loop(move |ui| {
        show(&ui, &names, previous.as_deref(), runtime, move |index| {
            let choice = index.map_or(DistributionChoice::Refresh, DistributionChoice::Select);
            let _ = send.send(choice);
        });
    })
    .map_err(|_| unavailable)?;
    loop {
        let response = receive.recv_timeout(Duration::from_millis(100));
        checkpoint()?;
        match response {
            Ok(choice) => return Ok(choice),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(unavailable),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}
