#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod linux;
// A forked test child can briefly retain a sibling test's flock until exec,
// even on CLOEXEC descriptors. Keep forks apart from lock-sensitive fixtures.
#[cfg(all(test, target_os = "linux"))]
static TEST_FORK_BARRIER: std::sync::RwLock<()> = std::sync::RwLock::new(());
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == wslctl_protocol::ssh::AUTHORIZE)
    {
        return keys::entry();
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == wslctl_protocol::accounts::REVOKE)
    {
        return keys::revoke();
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == wslctl_protocol::accounts::MANAGE)
    {
        return linux::manage::entry();
    }
    linux::entry()
}
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
