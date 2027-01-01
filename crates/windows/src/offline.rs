//! Only the offline GUI's executable entry point supplies payloads. Neither
//! the shared UI library, the CLI nor the Linux helper links these files.
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::OnceLock,
};

type Assets = &'static [(&'static str, &'static [u8])];
static BUNDLE: OnceLock<(Assets, Assets)> = OnceLock::new();

pub fn register(payloads: Assets, notices: Assets) {
    assert!(BUNDLE.set((payloads, notices)).is_ok());
}

pub fn available() -> bool {
    BUNDLE.get().is_some()
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn bytes(name: &str) -> Option<&'static [u8]> {
    BUNDLE.get()?.0.iter().find(|v| v.0 == name).map(|v| v.1)
}

pub fn export(parent: &Path) -> io::Result<()> {
    let (_, notices) = BUNDLE.get().ok_or_else(|| io::Error::other("no bundle"))?;
    let folder = parent.join("wslctl-licenses");
    fs::create_dir(&folder)?;
    for (name, data) in *notices {
        fs::File::create_new(folder.join(name))?.write_all(data)?;
    }
    Ok(())
}
