//! Single-instance selections never come from editable path or display text.
use super::*;
use slint::SharedString;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn reset(ui: &Wizard) {
    ui.set_summary_en("".into());
    ui.set_summary_zh("".into());
    ui.set_item_titles(ModelRc::default());
    ui.set_item_index(-1);
    ui.set_archives(ModelRc::default());
    ui.set_registered_names(ModelRc::default());
    ui.set_backup_preview("".into());
    ui.set_preview_time("".into());
    ui.set_restore_name("".into());
    ui.set_source("".into());
    ui.set_destination("".into());
    ui.set_detail_en("".into());
    ui.set_detail_zh("".into());
    ui.set_restore_conflict(false);
    ui.set_custom_destination(false);
}

pub(super) fn instances(ui: &Wizard) {
    report(ui, "", false);
    let titles = ui.get_rows().iter().map(|row| row.name).collect::<Vec<_>>();
    let index = ui.get_item_index().max(0);
    ui.set_item_titles(ModelRc::from(titles.as_slice()));
    if !titles.is_empty() {
        choose(ui, index);
    }
}

pub(super) fn archives(ui: &Wizard, data: &Value) {
    let rows = data["backups"].as_array().expect("backup array");
    report(ui, "", false);
    let mut titles = Vec::new();
    let mut archives = Vec::new();
    for row in rows {
        let m = &row["metadata"];
        let Some(name) = m["distro"].as_str() else {
            continue;
        };
        let path = row["source"].as_str().unwrap_or_default();
        archives.push(ArchiveRow {
            name: name.into(),
            path: path.into(),
            metadata: m.to_string().into(),
        });
        let base = path.rsplit(['\\', '/']).next().unwrap_or_default();
        titles.push(SharedString::from(format!(
            "{}   ·   {:.1} MiB   ·   {}",
            name,
            m["bytes"].as_u64().unwrap_or(0) as f64 / 1048576.,
            base
        )));
    }
    let names = data["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(SharedString::from)
        .collect::<Vec<_>>();
    ui.set_registered_names(ModelRc::from(names.as_slice()));
    ui.set_archives(ModelRc::from(archives.as_slice()));
    ui.set_item_titles(ModelRc::from(titles.as_slice()));
    if !titles.is_empty() {
        choose(ui, 0);
    }
    if titles.len() < rows.len() {
        report(ui, "已忽略损坏或不完整的备份。", true);
    }
}

fn archive_info(m: &Value, zh: bool) -> String {
    let f = |a: &str, b: &str| if zh { a.to_string() } else { b.to_string() };
    let yes = |v: &Value| match v.as_bool() {
        Some(true) => f("是", "Yes"),
        Some(false) => f("否", "No"),
        None => "—".into(),
    };
    let i = &m["instance"];
    let kind = match i["kind"].as_str() {
        Some("Managed") => f("受管", "Managed"),
        Some("External") => f("外部", "External"),
        Some("Linked") => f("已关联", "Linked"),
        Some("Restored") => f("已恢复", "Restored"),
        _ => "—".into(),
    };
    let created = m["created"]
        .as_i64()
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    format!(
        "{}   ·   WSL {}   ·   {kind}   ·   {} {}   ·   {}\n{}    {}   ·   {:.1} MiB\n{}    {}     ·     {}    {}     ·     {}    {}\n{}    {}\nSHA-256    {}",
        m["distro"].as_str().unwrap_or("—"),
        m["version"],
        i["distribution"].as_str().unwrap_or("—"),
        i["release"].as_str().unwrap_or(""),
        i["architecture"].as_str().unwrap_or("—"),
        f("备份时间", "Created"),
        created,
        m["bytes"].as_u64().unwrap_or(0) as f64 / 1048576.,
        f("备份前运行", "Running"),
        yes(&i["wasRunning"]),
        f("默认", "Default"),
        yes(&i["wasDefault"]),
        f("开机自启", "Sign-in"),
        yes(&i["autostart"]),
        f("原目录", "Original path"),
        i["location"].as_str().unwrap_or("—"),
        m["sha256"].as_str().unwrap_or("—")
    )
}

pub(super) fn restore_fields(ui: &Wizard) {
    let name = ui.get_restore_name();
    ui.set_restore_conflict(
        ui.get_registered_names()
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name.as_str())),
    );
    if !ui.get_custom_destination() {
        ui.set_destination(if wslctl_engine::validate_new_instance(&name).is_ok() {
            wslctl_windows::location(&name).unwrap_or_default().into()
        } else {
            "".into()
        });
    }
}

pub(super) fn choose(ui: &Wizard, index: i32) {
    if index < 0 || index as usize >= ui.get_item_titles().row_count() {
        return;
    }
    ui.set_item_index(index);
    report(ui, "", false);
    if ui.get_page() == 4 {
        let Some(row) = ui.get_archives().row_data(index as usize) else {
            return;
        };
        let Ok(m) = serde_json::from_str::<Value>(&row.metadata) else {
            return;
        };
        ui.set_source(row.path);
        ui.set_restore_name(row.name);
        ui.set_custom_destination(false);
        ui.set_detail_zh(archive_info(&m, true).into());
        ui.set_detail_en(archive_info(&m, false).into());
        restore_fields(ui);
    } else if matches!(ui.get_page(), 8 | 16) {
        let mut rows = ui.get_rows().iter().collect::<Vec<_>>();
        for (n, row) in rows.iter_mut().enumerate() {
            row.checked = n == index as usize && row.allowed;
        }
        let Some(row) = rows.get(index as usize) else {
            return;
        };
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        ui.set_preview_time(stamp.to_string().into());
        ui.set_backup_preview(management::backup_name(&row.name, stamp).into());
        ui.set_rows(ModelRc::from(rows.as_slice()));
        selection(ui);
    }
}
