//! Elevated side. No service, settings, API clients, shell commands or logs. The
//! clipboard is borrowed only to copy from a window without a UIA selection. The only registration lasts for this user-authorized interactive session.
use crate::{
    access::{Owned, Target, access, capture, foreground, identity, on_desktop},
    policy::{CAPTURE, CLIP_BUSY, HELD, NO_TEXT, PROTECTED, helper_serves},
    protocol::*,
    trust::*,
};
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{Pipes::*, SystemInformation::GetTickCount64, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const ID: i32 = 0x534c;
struct Registration;
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            UnregisterHotKey(null_mut(), ID);
        }
    }
}

fn send(pipe: &Owned, frame: &str) -> Result<(), &'static str> {
    let mut n = 0;
    if frame.len() > MAX_FRAME
        || unsafe {
            WriteFile(
                pipe.0,
                frame.as_ptr(),
                frame.len() as u32,
                &mut n,
                null_mut(),
            )
        } == 0
        || n as usize != frame.len()
    {
        return Err(DISCONNECTED);
    }
    Ok(())
}
/// Still the same client. Pick up a changed capture mode; any other input ends the session.
fn connected(pipe: &Owned, app: &Owned, mode: &mut &'static str) -> bool {
    let mut n = 0;
    if !alive(app)
        || unsafe { PeekNamedPipe(pipe.0, null_mut(), 0, null_mut(), &mut n, null_mut()) } == 0
    {
        return false;
    }
    if n == 0 {
        return true;
    }
    let mut bytes = [0u8; 16];
    let mut read = 0;
    // SAFETY: bounded buffer. The pipe is non-blocking and has data.
    if unsafe {
        ReadFile(
            pipe.0,
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            &mut read,
            null_mut(),
        )
    } == 0
    {
        return false;
    }
    decode_mode(&bytes[..read as usize])
        .map(|m| *mode = m)
        .is_ok()
}

fn hotkey(message: &MSG, key: Shortcut) -> bool {
    if message.message != WM_HOTKEY
        || !message.hwnd.is_null()
        || message.wParam != ID as usize
        || message.lParam as u32 & !MOD_NOREPEAT != (key.key << 16) | key.mods
    {
        return false;
    }
    // Do not trust a queued message alone. Check only the active shortcut at
    // that instant, reject stale repeats and a release before dispatch.
    let down = |vk: u32| unsafe { GetAsyncKeyState(vk as i32) < 0 };
    (unsafe { GetTickCount64() } as u32).wrapping_sub(message.time) < 350
        && down(key.key)
        && [0x12, 0x11, 0x10]
            .iter()
            .enumerate()
            .all(|(i, k)| down(*k) == (key.mods & (1 << i) != 0))
        && (down(0x5b) || down(0x5c)) == (key.mods & 8 != 0)
}

fn selected(t: Target, mode: &str, deadline: Instant) -> Result<Option<String>, &'static str> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, t.pid) };
    if handle.is_null() {
        return Err(REFUSED);
    }
    let process = Owned(handle);
    access(process.0)?;
    if !helper_serves(identity(process.0)?.integrity) {
        return Ok(None); // the normal client reads this window itself
    }
    let text = capture(t, mode, deadline)?;
    if foreground()? != t || access(process.0).is_err() {
        return Err(REFUSED);
    }
    Ok(Some(text))
}

pub fn run_helper() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [action, shortcut_name] = args.as_slice() else {
        return Err(REFUSED);
    };
    let key = shortcut(shortcut_name)?;
    if action != "--reader" || !crate::scheduler::authorized_reader(shortcut_name) {
        return Err(REFUSED);
    }
    let dir = installation(HELPER)?;
    if !on_desktop() || unsafe { identity(GetCurrentProcess())? }.integrity != 0x3000 {
        return Err(REFUSED);
    }
    let (app, pipe, pid) = unsafe {
        // SQOS identification prevents the medium server from impersonating us.
        let handle = CreateFileW(
            pipe_name()?.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(REFUSED);
        }
        let pipe = Owned(handle);
        let mut server = 0;
        if GetNamedPipeServerProcessId(pipe.0, &mut server) == 0 {
            return Err(REFUSED);
        }
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            server,
        );
        if handle.is_null() {
            return Err(REFUSED);
        }
        let app = Owned(handle);
        validate(&app, server, &dir.join(APP), true)?;
        if SetNamedPipeHandleState(pipe.0, &PIPE_NOWAIT, null(), null()) == 0 {
            return Err(REFUSED);
        }
        (app, pipe, server)
    };
    if unsafe { RegisterHotKey(null_mut(), ID, key.mods | MOD_NOREPEAT, key.key) } == 0 {
        return send(&pipe, "occupied");
    }
    let _registration = Registration;
    send(&pipe, "ready")?;
    // Leave the clipboard alone until the client has sent the user's setting.
    let mut mode = "primary";
    while connected(&pipe, &app, &mut mode) {
        // A UAC switch can occur when the user opens the target app. Keep
        // the session idle on that desktop; do not inspect or replay its input.
        let mut message = MSG::default();
        unsafe {
            MsgWaitForMultipleObjects(1, &app.0, 0, 200, QS_HOTKEY);
            if PeekMessageW(&mut message, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) == 0 {
                continue;
            }
        }
        if !crate::access::unlocked()
            || !hotkey(&message, key)
            || !connected(&pipe, &app, &mut mode)
        {
            continue;
        }
        let stamp = unsafe { GetTickCount64() };
        let Ok(t) = foreground() else {
            send(&pipe, "unknown")?;
            continue;
        };
        if t.pid == pid {
            send(&pipe, "unknown")?;
            continue;
        }
        if !crate::scheduler::authorized_reader(shortcut_name) {
            return Err(REFUSED);
        }
        if foreground().ok() != Some(t)
            || !connected(&pipe, &app, &mut mode)
            || unsafe { GetTickCount64() }.saturating_sub(stamp) > 350
        {
            send(&pipe, "unknown")?;
            continue;
        }
        let deadline = Instant::now() + CAPTURE;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(selected(t, mode, deadline));
            })
            .map_err(|_| DISCONNECTED)?;
        let Ok(result) = rx.recv_timeout(CAPTURE + Duration::from_millis(100)) else {
            // Process exit also ends a hung UIA provider call. No further requests.
            return send(&pipe, "timeout");
        };
        if !connected(&pipe, &app, &mut mode) {
            break;
        }
        // The grant may have been revoked while UI Automation was running.
        if !crate::scheduler::authorized_reader(shortcut_name) {
            return Err(REFUSED);
        }
        if !crate::access::unlocked() || foreground().ok() != Some(t) {
            send(&pipe, "unknown")?;
            continue;
        }
        match result {
            Ok(Some(text)) => send(&pipe, &format!("text {stamp} {} {} {text}", t.pid, t.hwnd))?,
            Ok(None) => send(&pipe, &format!("normal {stamp} {} {}", t.pid, t.hwnd))?,
            Err(PROTECTED) => send(&pipe, "protected")?,
            Err(NO_TEXT) => send(&pipe, "empty")?,
            Err(HELD) => send(&pipe, "held")?,
            Err(CLIP_BUSY) => send(&pipe, "busy")?,
            Err(_) => send(&pipe, "unknown")?,
        }
    }
    Ok(())
}
