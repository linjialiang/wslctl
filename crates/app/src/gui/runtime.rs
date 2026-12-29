use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use wslctl_windows::{Failure, runtime::Source};

pub(super) fn window_handle(ui: &Wizard) -> Option<isize> {
    match ui.window().window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    }
}

pub(super) fn clear(ui: &Wizard) {
    ui.set_choosing_runtime(false);
    ui.set_runtime_message("".into());
    ui.on_answer_runtime(|_| {});
}

pub(super) fn choose(weak: &slint::Weak<Wizard>, error: Failure) -> Result<Source> {
    wizard::checkpoint()?;
    let (send, receive) = mpsc::channel();
    weak.upgrade_in_event_loop(move |ui| {
        if ui.get_page() != 1 || !ui.get_administrator() || ui.get_pausing() {
            return;
        }
        ui.invoke_poll();
        let text = match error.reason {
            "windows.wsl-native" => "微软原生安装或更新未完成。请检查网络和 Microsoft Store 服务，或选择官方 MSI 安装包。",
            _ => error.message,
        };
        ui.set_runtime_message(format!("{text}\n{}", error.reason).into());
        ui.set_choosing_runtime(true);
        let weak = ui.as_weak();
        ui.on_answer_runtime(move |answer| {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_choosing_runtime() || ui.get_page() != 1 || ui.get_pausing() { return; }
            let choice = match answer {
                0 => Source::Native,
                1 => Source::Github,
                3 => Source::Web,
                2 => {
                    let Some(handle) = window_handle(&ui) else { return };
                    match wizard::select_msi(handle).and_then(|path|path.as_deref().map(Source::parse).transpose()) {
                        Ok(Some(source)) => source,
                        Ok(None) => return,
                        Err(e) => {
                            ui.set_runtime_message(e.message.into());
                            return;
                        }
                    }
                }
                _ => return,
            };
            ui.set_choosing_runtime(false);
            let _ = send.send(choice);
        });
    }).map_err(|_|error)?;
    loop {
        let result = receive.recv_timeout(Duration::from_millis(100));
        wizard::checkpoint()?;
        match result {
            Ok(source) => return Ok(source),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(error),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}
