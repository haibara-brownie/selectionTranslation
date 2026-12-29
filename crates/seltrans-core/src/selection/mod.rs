//! 取词：把用户当前选中的文本抓过来。
//!
//! 这是全项目最依赖平台的一块，三家的路子完全不同：
//!
//! | 平台 | 首选 | 兜底 |
//! |---|---|---|
//! | Linux / Wayland | 主选区（`wl-paste --primary`），划完词就能读 | 模拟 Ctrl+C（ydotool） |
//! | macOS | 辅助功能 API 读 `kAXSelectedTextAttribute` | 模拟 ⌘C |
//! | Windows | UI Automation 选区 | 模拟 Ctrl+Insert / Ctrl+C，管理员窗口由取词助手完成 |
//!
//! 必须在浮窗显示前取词：模拟复制的按键发给当前有焦点的窗口。

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub mod linux_setup;
#[cfg(target_os = "linux")]
pub use linux::grab;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "macos")]
pub use macos::grab;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;
#[cfg(target_os = "windows")]
pub use windows::{grab, preview_clipboard};

// 三家之外（BSD 之类）：不假装能取词，明确说没实现
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use unsupported as platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub use unsupported::grab;

/// 「关于」页依赖自检的一项。
pub struct Dep {
    pub name: String,
    pub ok: bool,
    pub note: String,
    /// 能在软件里一键处理的才有，目前只有 Linux
    pub id: Option<&'static str>,
    pub can_install: bool,
    pub can_remove: bool,
}
impl From<(String, bool, String)> for Dep {
    fn from((name, ok, note): (String, bool, String)) -> Self {
        Self {
            name,
            ok,
            note,
            id: None,
            can_install: false,
            can_remove: false,
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::deps_report;
#[cfg(not(target_os = "linux"))]
pub fn deps_report() -> Vec<Dep> {
    platform::deps_report().into_iter().map(Dep::from).collect()
}
