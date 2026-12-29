use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-env-changed=WSLCTL_AGENT");
    println!("cargo:rustc-check-cfg=cfg(bundled_agent)");
    if let Some(path) = env::var_os("WSLCTL_AGENT") {
        let source = PathBuf::from(path).canonicalize().expect("Linux agent");
        println!("cargo:rerun-if-changed={}", source.display());
        let data = fs::read(source).expect("read agent");
        assert!(
            data.starts_with(b"\x7fELF\x02\x01") && data.get(18..20) == Some(&[62, 0]),
            "expected x64 Linux ELF"
        );
        fs::write(
            PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("agent"),
            data,
        )
        .unwrap();
        println!("cargo:rustc-cfg=bundled_agent");
    }
}
