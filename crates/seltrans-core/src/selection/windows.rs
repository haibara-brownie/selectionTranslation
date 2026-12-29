//! Windows 取词：先读 UI Automation 选区，读不到再模拟复制并还原剪贴板。
//!
//! 实现在 `seltrans-assist`，普通窗口由主程序调用，管理员窗口由取词助手调用，
//! 两边走同一套检查。不改变进程权限；密码框、锁屏和权限更高的窗口一律停止。
use crate::logging;
use seltrans_assist::access::{capture, foreground, on_desktop};
use seltrans_assist::policy::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub fn grab(mode: &str) -> Result<String, String> {
    let result = capture_selection(mode);
    // 不记原文，日志可能被用户贴到 issue 里
    match &result {
        Ok(text) => logging::info(&format!("取词成功：{} 字符", text.chars().count())),
        Err(e) => logging::warn(&format!("取词失败，方式={mode}：{e}")),
    }
    result
}

fn capture_selection(mode: &str) -> Result<String, String> {
    let deadline = Instant::now() + CAPTURE;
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
            let _ = tx.send(capture(target, &mode, deadline));
        })
        .map_err(|_| UNKNOWN)?;
    rx.recv_timeout(CAPTURE + Duration::from_millis(100))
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
            "模拟复制".into(),
            true,
            "读不到选区时先发 Ctrl+Insert 再发 Ctrl+C，随后还原剪贴板。命令行窗口只发 Ctrl+Insert，不会中断正在运行的命令。".into(),
        ),
        (
            "管理员窗口".into(),
            true,
            "在设置 → 通用安装管理员窗口取词助手后可直接取词。未安装时请在原应用复制，再到浮窗预览。".into(),
        ),
    ]
}
