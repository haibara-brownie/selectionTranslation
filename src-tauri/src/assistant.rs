//! Persistent grant and per-process connection are independent. Only a foreground
//! settings action may run the separate authorization executable.
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    grant: &'static str,
    active: bool,
    pending: bool,
    message: String,
}

#[cfg(windows)]
mod session {
    use super::Status;
    use crate::{
        hotkey,
        windows::{self, TranslateRequest},
    };
    use seltrans_assist::{
        access::foreground,
        client,
        login::{Grant, MISSING, PARTIAL},
        protocol::{Event, shortcut},
        scheduler,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use tauri::{AppHandle, Emitter};
    use tauri_plugin_global_shortcut::GlobalShortcutExt;

    struct State {
        stop: Option<Arc<AtomicBool>>,
        status: Status,
    }
    static STATE: Mutex<State> = Mutex::new(State {
        stop: None,
        status: Status {
            grant: "off",
            active: false,
            pending: false,
            message: String::new(),
        },
    });

    static MANAGING: AtomicBool = AtomicBool::new(false);
    pub fn busy() -> bool {
        STATE.lock().unwrap().stop.is_some() || MANAGING.load(Ordering::Acquire)
    }
    pub fn status() -> Status {
        let mut status = STATE.lock().unwrap().status.clone();
        status.pending |= MANAGING.load(Ordering::Acquire);
        match scheduler::status(&hotkey::current().0) {
            Ok(Grant::Off) => status.grant = "off",
            Ok(Grant::Installed) => status.grant = "installed",
            Ok(Grant::Incomplete) => {
                status.grant = "incomplete";
                if !status.pending {
                    status.message = PARTIAL.into();
                }
            }
            Err(e) => {
                status.grant = if e == MISSING { "missing" } else { "unknown" };
                status.message = e.into();
            }
        }
        status
    }
    fn publish(app: &AppHandle, active: bool, pending: bool, message: &str) {
        {
            let mut state = STATE.lock().unwrap();
            state.status = Status {
                grant: "off",
                active,
                pending,
                message: message.into(),
            };
            if !active && !pending {
                state.stop = None;
            }
        }
        let _ = app.emit_to(windows::SETTINGS, "seltrans://assistant", status());
    }

    pub fn action(app: AppHandle, action: &str) -> Result<Status, String> {
        if MANAGING.swap(true, Ordering::AcqRel) {
            return Err("正在更改助手状态，请稍候。".into());
        }
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MANAGING.store(false, Ordering::Release);
            }
        }
        let guard = Reset;
        let key = hotkey::current().0;
        if matches!(action, "revoke" | "pause") {
            let partial = if action == "revoke" {
                match client::manage(true, &key) {
                    Ok(()) => false,
                    Err(PARTIAL) => true,
                    Err(e) => return Err(e.into()),
                }
            } else {
                false
            };
            let mut state = STATE.lock().unwrap();
            if let Some(flag) = &state.stop {
                flag.store(true, Ordering::Release);
                state.status.pending = true;
                state.status.message = "正在停止助手…".into();
            } else {
                state.status.message = if partial {
                    PARTIAL
                } else if action == "revoke" {
                    "已卸载助手。"
                } else {
                    "本次已暂停。"
                }
                .into();
            }
            drop(state);
            if partial {
                return Err(PARTIAL.into());
            }
        } else {
            if STATE.lock().unwrap().stop.is_some() {
                return Err("正在运行，请先暂停。".into());
            }
            match action {
                "enable" | "repair" => client::manage(false, &key)?,
                "connect" => {}
                _ => return Err("无效的助手操作".into()),
            }
            connect(app)?;
        }
        drop(guard);
        Ok(status())
    }
    pub fn resume(app: AppHandle) {
        // A missing or invalid registration is never repaired silently.
        let _ = std::thread::Builder::new()
            .name("seltrans-login-check".into())
            .spawn(move || {
                for _ in 0..20 {
                    if busy() {
                        return;
                    }
                    match scheduler::status(&hotkey::current().0) {
                        Ok(Grant::Installed)
                            if seltrans_assist::login::should_resume(
                                Grant::Installed,
                                seltrans_assist::access::unlocked(),
                                busy(),
                            ) =>
                        {
                            if let Err(e) = connect(app.clone())
                                && !busy()
                            {
                                publish(&app, false, false, &e);
                            }
                            return;
                        }
                        Ok(Grant::Off | Grant::Incomplete) => return,
                        Err(e) if e != seltrans_assist::login::POLICY => return,
                        _ => std::thread::sleep(std::time::Duration::from_millis(500)),
                    }
                }
            });
    }
    fn connect(app: AppHandle) -> Result<(), String> {
        let key = hotkey::current().0;
        shortcut(&key)?;
        client::available()?;
        client::set_mode(&seltrans_core::config::Config::load().selection_mode);
        if scheduler::status(&key)? != Grant::Installed {
            return Err(PARTIAL.into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut state = STATE.lock().unwrap();
            if state.stop.is_some() {
                return Err("助手已在启动或运行。".into());
            }
            state.stop = Some(stop.clone());
            state.status = Status {
                grant: "installed",
                active: false,
                pending: true,
                message: "正在核验登录任务并连接…".into(),
            };
        }
        let thread_app = app.clone();
        let result = std::thread::Builder::new()
            .name("selection-assistant".into())
            .spawn(move || {
                let app = thread_app;
                if app.global_shortcut().is_registered(key.as_str())
                    && let Err(e) = app.global_shortcut().unregister(key.as_str())
                {
                    publish(
                        &app,
                        false,
                        false,
                        &format!("快捷键移交失败，未启动助手。{e}"),
                    );
                    return;
                }
                let session = client::session(&key, &stop, |event| {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    let req = match event {
                        Event::Ready => {
                            publish(&app, true, false, &format!("{key} · 等待按键"));
                            return;
                        }
                        Event::Normal => TranslateRequest::default(),
                        Event::Text(text) => TranslateRequest {
                            text: Some(text),
                            ..Default::default()
                        },
                        Event::Error(error) => {
                            publish(&app, true, false, &format!("助手运行中 · {error}"));
                            TranslateRequest {
                                error: Some(error.into()),
                                ..Default::default()
                            }
                        }
                        Event::Stop(_) => return,
                    };
                    // Pin the current foreground through the main-thread handoff. No
                    // caller-supplied window ID is ever used to ask the helper to read.
                    let seen = foreground().ok();
                    let queued = std::time::Instant::now();
                    let h = app.clone();
                    let stopped = stop.clone();
                    let _ = app.run_on_main_thread(move || {
                        if stopped.load(Ordering::Acquire) || queued.elapsed().as_millis() > 500 {
                            return;
                        }
                        if seen.is_none()
                            || seen != foreground().ok()
                            || !seltrans_assist::access::unlocked()
                        {
                            return;
                        }
                        let req = if req.text.is_none() && req.error.is_none() {
                            windows::prepare(req)
                        } else {
                            req
                        };
                        if !stopped.load(Ordering::Acquire) {
                            let _ = windows::open_popup(&h, req);
                        }
                    });
                });
                stop.store(true, Ordering::Release);
                let mut message = session.err().unwrap_or("已关闭助手。").to_string();
                if message == seltrans_assist::policy::TIMEOUT
                    && seltrans_assist::access::unlocked()
                {
                    let h = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        let _ = windows::open_popup(
                            &h,
                            TranslateRequest {
                                error: Some("取词超时，助手已关闭。".into()),
                                ..Default::default()
                            },
                        );
                    });
                }
                if let Err(error) = hotkey::reload(&app) {
                    message.push_str(&format!(" 恢复快捷键失败，仍可用托盘。{error}"));
                }
                publish(&app, false, false, &message);
            });
        if result.is_err() {
            publish(&app, false, false, "无法启动助手线程。");
        }
        Ok(())
    }
}
#[cfg(windows)]
pub use session::{busy, resume};

#[tauri::command]
pub fn assistant_status() -> Status {
    #[cfg(windows)]
    {
        session::status()
    }
    #[cfg(not(windows))]
    {
        Status {
            grant: "off",
            active: false,
            pending: false,
            message: "仅限 Windows".into(),
        }
    }
}

#[tauri::command]
pub async fn set_assistant(window: tauri::WebviewWindow, action: String) -> Result<Status, String> {
    if window.label() != crate::windows::SETTINGS {
        return Err("只能在设置窗口中操作。".into());
    }
    #[cfg(windows)]
    {
        use tauri::Manager;
        {
            let url = window.url().map_err(|_| "无法核验设置窗口")?;
            if cfg!(debug_assertions)
                || url.host_str() != Some("tauri.localhost")
                || url.path() != "/settings.html"
                || !window.is_focused().unwrap_or(false)
                || !window.is_visible().unwrap_or(false)
            {
                return Err("只能从正式安装版的设置页操作。".into());
            }
        }
        let handle = window.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || session::action(handle, &action))
            .await
            .map_err(|_| "操作中断".to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = action;
        Err("仅限 Windows".into())
    }
}
