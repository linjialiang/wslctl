use super::{Result, bad};

pub(crate) fn generate(_preview: bool) -> Result<String> {
    generate_for("Debian", _preview)
}
pub(crate) fn generate_for(prefix: &str, _preview: bool) -> Result<String> {
    choose(
        prefix,
        || getrandom::u32().map_err(|_| bad("无法生成随机实例名，请手动填写")),
        |_name| {
            #[cfg(all(windows, target_arch = "x86_64"))]
            if !_preview {
                return wslctl_windows::wizard::generated_target_available(_name);
            }
            Ok(true)
        },
    )
}

fn choose(
    prefix: &str,
    mut random: impl FnMut() -> Result<u32>,
    mut free: impl FnMut(&str) -> Result<bool>,
) -> Result<String> {
    for _ in 0..16 {
        let name = format!("{prefix}-{:08x}", random()?);
        if free(&name)? {
            return Ok(name);
        }
    }
    Err(bad("未找到可用的实例名和目录，请手动指定"))
}

#[test]
fn skips_collisions_and_fails_closed() {
    let mut ids = [1, 0xbeef].into_iter();
    assert_eq!(
        choose(
            "Debian",
            || Ok(ids.next().unwrap()),
            |name| Ok(name != "Debian-00000001")
        )
        .unwrap(),
        "Debian-0000beef"
    );
    assert!(choose("Debian", || Ok(0), |_| Ok(false)).is_err());
    assert!(choose("Debian", || Ok(0), |_| Err(bad("unreadable"))).is_err());
}
