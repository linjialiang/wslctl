use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/wslctl.rc");
    println!("cargo:rerun-if-changed=assets/wslctl.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let native = env::var("HOST").unwrap().contains("windows");
    let (mut compiler, resource) = match env::var("TARGET").unwrap().as_str() {
        "x86_64-pc-windows-msvc" => {
            let mut rc = Command::new(if native { "rc.exe" } else { "llvm-rc" });
            if !native {
                // Older llvm-rc versions skip preprocessing and treat this flag as an input file.
                let help = Command::new(rc.get_program())
                    .arg("/?")
                    .output()
                    .expect("Install llvm-rc to compile Windows resources");
                assert!(help.status.success(), "Failed to query llvm-rc options");
                if String::from_utf8_lossy(&help.stdout).contains("/no-preprocess") {
                    rc.arg("/no-preprocess");
                }
            }
            rc.arg("/FO");
            (rc, out.join("wslctl.res"))
        }
        "x86_64-pc-windows-gnu" => {
            let mut rc = Command::new(if native {
                "windres"
            } else {
                "x86_64-w64-mingw32-windres"
            });
            println!("cargo:rerun-if-env-changed=CC_x86_64_pc_windows_gnu");
            if let Ok(cc) = env::var("CC_x86_64_pc_windows_gnu") {
                rc.arg(format!("--preprocessor={cc}"))
                    .args(["--preprocessor-arg=-E", "--preprocessor-arg=-xc"]);
            }
            rc.args(["-O", "coff", "-o"]);
            (rc, out.join("wslctl.o"))
        }
        _ => return,
    };
    let status = compiler
        .arg(&resource)
        .arg("assets/wslctl.rc")
        .status()
        .expect(
            "Install the Windows SDK resource compiler, llvm-rc or MinGW windres for this target",
        );
    assert!(
        status.success(),
        "Windows application icon compilation failed"
    );
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}
