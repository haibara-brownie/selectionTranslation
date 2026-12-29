#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
fn main() {
    use seltrans_assist::{login, protocol, scheduler::*};
    let result = setup();
    if std::env::args().nth(1).as_deref() == Some("--uninstall-login") {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let msg = result.err().unwrap_or("已清理当前账户的登录与取词任务。");
        let text = msg.encode_utf16().chain([0]).collect::<Vec<_>>();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                windows_sys::w!("划词翻译"),
                MB_OK,
            );
        }
    }
    std::process::exit(match result {
        Ok(()) => 0,
        Err(protocol::CANCELLED) => EXIT_CANCEL,
        Err(login::ACCOUNT) => EXIT_ACCOUNT,
        Err(login::UNSAFE) => EXIT_CONFLICT,
        Err(login::PARTIAL) => EXIT_PARTIAL,
        Err(_) => 1,
    } as i32)
}
#[cfg(not(windows))]
fn main() {}
