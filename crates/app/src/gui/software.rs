use super::{OptionRow, Wizard};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};
use wslctl_engine::{
    DOCKER_SOURCES, Gitea, Group, LEGACY_DOCKER_SOURCES, Preset, SOFTWARE, SoftwareDraft,
};
use wslctl_storage::Software;

pub(super) fn docker_choice(source: Option<&str>) -> i32 {
    DOCKER_SOURCES
        .iter()
        .position(|s| Some(*s) == source)
        .unwrap_or_default() as i32
}

pub(super) fn docker_source(choice: i32) -> Option<String> {
    DOCKER_SOURCES.get(choice as usize).map(|v| v.to_string())
}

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
    reset(ui, &draft, SoftwareDraft::default());
    draft
}

pub(super) fn reset(ui: &Wizard, state: &Draft, draft: SoftwareDraft) {
    ui.set_git_name("".into());
    ui.set_git_email("".into());
    ui.set_utilities(false);
    *state.borrow_mut() = draft;
    render(ui, &state.borrow());
    load(ui, &Software::default());
}

pub(super) fn load(ui: &Wizard, previous: &Software) {
    // On legacy installations an unchanged checkbox leaves custom helpers alone.
    let store = previous
        .git_credential_store
        .unwrap_or_else(|| !previous.selection.has("git") || previous.missing().contains("git"));
    ui.set_git_store_saved(store);
    ui.set_git_store(store);
    // An existing single mirror is neither of the two new choices. A placeholder
    // lets users explicitly switch to either one without changing it on load.
    let legacy = previous
        .sources
        .docker
        .as_deref()
        .filter(|id| LEGACY_DOCKER_SOURCES.contains(id));
    ui.set_docker_legacy(legacy.unwrap_or_default().into());
    let source = if legacy.is_some() {
        -1
    } else if ui.get_docker_installed() || previous.sources.docker.is_some() {
        docker_choice(previous.sources.docker.as_deref())
    } else {
        ui.get_docker_default()
    };
    ui.set_docker_source_saved(source);
    ui.set_docker_source(source);
    let config = previous.gitea.clone().unwrap_or_default();
    ui.set_gitea_unreachable(false);
    ui.set_gitea_url(config.url().into());
    ui.set_gitea_lan(config.lan_host.is_some());
    ui.set_gitea_host(config.lan_host.unwrap_or_default().into());
    ui.set_gitea_web(config.web_port.to_string().into());
    ui.set_gitea_ssh(config.ssh_port.to_string().into());
    ui.set_gitea_fingerprint(
        previous
            .gitea_fingerprint
            .as_deref()
            .unwrap_or_default()
            .into(),
    );
    ui.set_invalid_gitea(false);
}

fn gitea_config(ui: &Wizard) -> Option<Gitea> {
    let config = Gitea {
        lan_host: ui
            .get_gitea_lan()
            .then(|| ui.get_gitea_host().trim().to_owned()),
        web_port: ui.get_gitea_web().trim().parse().ok()?,
        ssh_port: ui.get_gitea_ssh().trim().parse().ok()?,
    };
    config.valid().then_some(config)
}

pub(super) fn apply(ui: &Wizard, draft: &SoftwareDraft, software: &mut Software) -> bool {
    software.selection = draft.additions();
    if ui.get_git_selected()
        && (draft.needs_git() || ui.get_git_store() != ui.get_git_store_saved())
    {
        software.selection.toggle("git", true);
        software.git_credential_store = Some(ui.get_git_store());
    }
    if ui.get_docker_selected()
        && (!draft.installed.has("docker")
            || ui.get_docker_source() != ui.get_docker_source_saved())
    {
        software.selection.toggle("docker", true);
        // When a deferred installation is retried, keep its recorded source.
        software.sources.docker = if ui.get_docker_source() == -1 {
            Some(ui.get_docker_legacy().to_string())
        } else {
            docker_source(ui.get_docker_source())
        };
    }
    if software.selection.has("gitea") {
        let Some(config) = gitea_config(ui) else {
            ui.set_invalid_gitea(true);
            ui.set_setup(2);
            return false;
        };
        ui.set_gitea_url(config.url().into());
        ui.set_invalid_gitea(false);
        ui.set_gitea_ssh(config.ssh_port.to_string().into());
        software.gitea = Some(config);
    }
    true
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
    ui.set_git_selected(selected.has("git") || draft.installed.has("git"));
    ui.set_docker_selected(selected.has("docker") || draft.installed.has("docker"));
    ui.set_docker_installed(draft.installed.has("docker"));
    ui.set_gitea_selected(selected.has("gitea") || draft.installed.has("gitea"));
    ui.set_gitea_installed(draft.installed.has("gitea"));
    ui.set_invalid_gitea(false);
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
