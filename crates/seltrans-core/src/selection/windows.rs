//! 先检查窗口、桌面、令牌和敏感控件。UIA 或同级原生编辑控件复制。
//! 不改变进程权限、不模拟按键。无法确认的目标只允许用户手动导入。
#[path = "windows_copy.rs"]
mod native_copy;
use crate::logging;
use seltrans_assist::access::{Target, capture, foreground, on_desktop};
use seltrans_assist::policy::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub fn grab(mode: &str) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_millis(1500);
    let mode = mode.to_owned();
    let target = foreground()?;
    // Bound both caller wait and the number of potentially blocked UIA providers.
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("取词仍在等待响应，请手动复制。".into());
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }
    let reset = Reset;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("seltrans-grab".into())
        .spawn(move || {
            let _reset = reset;
            let _ = tx.send(capture(target, &mode, |verify| {
                native_copy::copy(target, deadline, verify)
            }));
        })
        .map_err(|_| UNKNOWN)?;
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| TIMEOUT)?
        .map_err(String::from)
}

pub fn preview_clipboard() -> Result<String, String> {
    if !seltrans_assist::access::unlocked() {
        return Err(UNKNOWN.into());
    }
    let text = arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .map_err(|_| "未读到文本，请重新复制后再试。")?;
    if logging::is_blank(&text) || text.len() > 262144 {
        return Err("文本为空或过长，请重新复制一小段。".into());
    }
    Ok(text)
}

pub fn deps_report() -> Vec<(String, bool, String)> {
    vec![
        (
            "UI Automation".into(),
            on_desktop(),
            "普通桌面可读取同一用户的选区，取决于控件是否支持 TextPattern。".into(),
        ),
        (
            "同级复制".into(),
            true,
            "仅支持可核验的标准编辑控件，剪贴板原有图片、富文本等格式时跳过。".into(),
        ),
        (
            "管理员窗口".into(),
            true,
            "目标权限更高时，请在原应用复制，粘贴到浮窗，核对后翻译。".into(),
        ),
    ]
}
