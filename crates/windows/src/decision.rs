//! Installer callbacks live only for the worker that owns the task lock.
use crate::{ComponentIssue, Failure, Result};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};
type Picker = Box<dyn Fn(&ComponentIssue, &str, bool) -> Result<&'static str>>;
thread_local! {static PICKER:RefCell<Option<Picker>>=const{RefCell::new(None)};}
static SWITCH: AtomicBool = AtomicBool::new(false);
pub fn request_builtin() {
    SWITCH.store(true, Ordering::Release)
}
pub fn with_software_picker<T>(callback: Picker, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Picker>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PICKER.set(self.0.take());
        }
    }
    let _restore = Restore(PICKER.replace(Some(callback)));
    f()
}
pub fn choose_software(
    issue: &ComponentIssue,
    reason: &str,
    can_skip: bool,
) -> Result<&'static str> {
    PICKER.with_borrow(|slot| {
        slot.as_ref().ok_or(Failure::new(
            "guest",
            "base.choice",
            "当前安装任务无法接收选择",
        ))?(issue, reason, can_skip)
    })
}
#[cfg(windows)]
pub(crate) fn take_switch() -> bool {
    SWITCH.swap(false, Ordering::AcqRel)
}
