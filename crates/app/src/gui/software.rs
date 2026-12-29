use super::{OptionRow, Wizard};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};
use wslctl_engine::{Group, Preset, SOFTWARE, SoftwareDraft};

pub(super) type Draft = Rc<RefCell<SoftwareDraft>>;
pub(super) fn connect(ui: &Wizard) -> Draft {
    let weak = ui.as_weak();
    ui.on_validate_user(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let error = wslctl_engine::validate_new_user(&name)
            .err()
            .unwrap_or_default();
        if matches!(ui.get_page(), 13 | 15) {
            ui.set_repair_error(error.into());
        } else {
            ui.set_user_error(error.into());
        }
    });
    let draft = Draft::default();
    let state = draft.clone();
    let weak = ui.as_weak();
    ui.on_target_edited(move || {
        let Some(ui) = weak.upgrade() else { return };
        reset(&ui, &state, SoftwareDraft::default());
        ui.set_plan_path("".into());
    });
    let state = draft.clone();
    let weak = ui.as_weak();
    ui.on_pick(move |id, on| {
        let Some(ui) = weak.upgrade() else { return };
        state.borrow_mut().select(&id, on);
        render(&ui, &state.borrow());
    });
    let state = draft.clone();
    let weak = ui.as_weak();
    ui.on_preset(move |action| {
        let Some(ui) = weak.upgrade() else { return };
        let group = if ui.get_utilities() {
            Group::Utilities
        } else {
            Group::Development
        };
        let preset = match action.as_str() {
            "recommended" => Preset::Recommended,
            "all" => Preset::All,
            "clear" => Preset::Clear,
            _ => return,
        };
        state.borrow_mut().apply(group, preset);
        render(&ui, &state.borrow());
    });
    render(ui, &draft.borrow());
    draft
}

pub(super) fn reset(ui: &Wizard, state: &Draft, draft: SoftwareDraft) {
    ui.set_git_name("".into());
    ui.set_git_email("".into());
    ui.set_utilities(false);
    *state.borrow_mut() = draft;
    render(ui, &state.borrow());
}
fn render(ui: &Wizard, draft: &SoftwareDraft) {
    let selected = draft.additions();
    let mut added = Vec::new();
    let mut auto = Vec::new();
    let mut kept = Vec::new();
    let mut dev = Vec::new();
    let mut tools = Vec::new();
    for o in SOFTWARE {
        let installed = draft.installed.has(o.id);
        let requested = selected.has(o.id);
        let implicit = requested && !installed && !draft.explicitly_selected(o.id);
        let pending = draft.pending(o.id);
        if installed {
            kept.push(o.name)
        } else if implicit {
            auto.push(o.name)
        } else if requested {
            added.push(o.name)
        }
        let status = if installed {
            "已安装"
        } else if pending {
            "待补装"
        } else if implicit {
            "依赖"
        } else {
            ""
        };
        let row = OptionRow {
            id: o.id.into(),
            name: o.name.into(),
            hint: o.description.into(),
            checked: installed || requested,
            installed,
            status: status.into(),
        };
        match o.group {
            Group::Development => dev.push(row),
            Group::Utilities => tools.push(row),
        }
    }
    let count = |v: &[OptionRow]| format!("{}/{}", v.iter().filter(|r| r.checked).count(), v.len());
    ui.set_dev_count(count(&dev).into());
    ui.set_tool_count(count(&tools).into());
    ui.set_development(slint::ModelRc::from(dev.as_slice()));
    ui.set_tools(slint::ModelRc::from(tools.as_slice()));
    ui.set_needs_git(draft.needs_git());
    if !draft.needs_git() {
        ui.set_git_name("".into());
        ui.set_git_email("".into());
    }
    let mut summary = Vec::new();
    if !added.is_empty() {
        summary.push(format!("本次选择    {}", added.join("、")));
    }
    if !auto.is_empty() {
        summary.push(format!("自动依赖    {}", auto.join("、")));
    }
    if !kept.is_empty() {
        summary.push(format!("保留已装    {}", kept.join("、")));
    }
    if draft.git_pending && !draft.needs_git() {
        summary.push("Git 仍待补装".into())
    }
    if summary.is_empty() {
        summary.push("仅配置必装项，不添加可选软件。".into());
    }
    ui.set_total((added.len() + auto.len()) as i32);
    ui.set_summary(summary.join("\n").into());
    let mut changes = Vec::new();
    if selected.has("upgrade") && !draft.installed.has("upgrade") {
        changes.push("完整升级 Debian")
    }
    if selected.has("ssh") && !draft.installed.has("ssh") {
        changes.push("启动 SSH 服务")
    }
    if selected.has("docker") && !draft.installed.has("docker") {
        changes.push("授予 Docker 组等同 root 的权限")
    }
    if selected.has("zsh") && !draft.installed.has("zsh") {
        changes.push("更改默认 Shell")
    }
    ui.set_effects(changes.join("、").into());
}
