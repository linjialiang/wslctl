// Read only existing event files. Never wait for a WSL probe or acquire the deployment lock.
use super::*;

pub(super) fn export(ui: &Wizard, open: bool) {
    if ui.get_exporting() {
        return;
    }
    let running = ui.get_page() == 1;
    ui.set_exporting(true);
    ui.set_report_info("正在生成脱敏报告…".into());
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = wslctl_windows::report(true, None);
        let failed_to_open = open
            && result.as_ref().is_ok_and(|v| {
                wizard::open_report(v["archive"].as_str().unwrap_or_default()).is_err()
            });
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_exporting(false);
            if running && ui.get_page() == 2 {
                export(&ui, false);
                return;
            }
            match result {
                Ok(data) => {
                    let path = data["archive"].as_str().unwrap_or_default();
                    ui.set_install_archive(path.into());
                    ui.set_report_info(
                        if failed_to_open {
                            "打开失败，请复制 ZIP 路径"
                        } else if data["events"] == 0 {
                            "未找到事件，报告不完整"
                        } else if data["incomplete"] == true {
                            "已导出，部分事件缺失"
                        } else if running {
                            "快照已保存，可复制路径"
                        } else {
                            "报告已保存，可复制路径"
                        }
                        .into(),
                    );
                }
                Err(_) => ui.set_report_info("导出失败，请检查目录和空间".into()),
            }
        });
    });
}
