//! Query-only selection access shared by the normal client and the standalone helper.
//! The latter never supplies a clipboard fallback.
use crate::policy::*;
use std::ptr::null_mut;
use windows::Win32::{
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
        UIA_TextPatternId,
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{
        EqualSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
        TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
        TokenElevationType, TokenIntegrityLevel, TokenSessionId, TokenUser,
    },
    System::{
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop,
            UOI_NAME,
        },
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::WindowsAndMessaging::*,
};

pub(crate) struct Owned(pub(crate) HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: wraps only successfully opened, non-pseudo handles.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

// Token information contains pointers into the output allocation. Do not move
// the backing storage while comparing SIDs. An insufficient buffer fails closed.
pub(crate) struct Identity {
    user: Box<[usize; 64]>,
    pub(crate) session: u32,
    pub(crate) integrity: u32,
    pub(crate) elevation: i32,
}
pub(crate) fn identity(process: HANDLE) -> Result<Identity, &'static str> {
    // SAFETY: only borrowed process handles, query-only access, aligned buffers.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(UNKNOWN);
        }
        let token = Owned(token);
        let query = |class: TOKEN_INFORMATION_CLASS| {
            let mut data = Box::new([0usize; 64]);
            let mut written = 0;
            if GetTokenInformation(
                token.0,
                class,
                data.as_mut_ptr().cast(),
                size_of_val(&*data) as u32,
                &mut written,
            ) == 0
            {
                return Err(UNKNOWN);
            }
            Ok(data)
        };
        let user = query(TokenUser)?;
        let session = query(TokenSessionId)?[0] as u32;
        let label = query(TokenIntegrityLevel)?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        if sid.is_null() {
            return Err(UNKNOWN);
        }
        let index = (*GetSidSubAuthorityCount(sid))
            .checked_sub(1)
            .ok_or(UNKNOWN)?;
        let integrity = *GetSidSubAuthority(sid, index.into());
        Ok(Identity {
            user,
            session,
            integrity,
            elevation: query(TokenElevationType)?[0] as i32,
        })
    }
}

impl Identity {
    pub(crate) fn sid(&self) -> windows_sys::Win32::Security::PSID {
        unsafe { (*self.user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
    pub(crate) fn same_user(&self, other: &Self) -> bool {
        !self.sid().is_null()
            && !other.sid().is_null()
            && unsafe { EqualSid(self.sid(), other.sid()) != 0 }
    }
}

pub(crate) fn access(process: HANDLE) -> Result<Access, &'static str> {
    let target = identity(process)?;
    // SAFETY: both users own the token buffers throughout the comparison.
    unsafe {
        let own = identity(GetCurrentProcess())?;
        allow_target(
            own.integrity,
            target.integrity,
            own.same_user(&target),
            own.session == target.session,
        )
    }
}

/// Do not treat a disconnected RDP session as an interactive user desktop.
pub fn unlocked() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::*;
    unsafe {
        let mut raw = null_mut();
        let mut bytes = 0;
        if WTSQuerySessionInformationW(
            null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut raw,
            &mut bytes,
        ) == 0
            || raw.is_null()
        {
            return false;
        }
        // SAFETY: validate the level and returned length before reading the tagged union.
        let active = if bytes as usize >= size_of::<WTSINFOEXW>() {
            let info = &*raw.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionState == WTSActive
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        } else {
            false
        };
        WTSFreeMemory(raw.cast());
        active && on_desktop()
    }
}
pub fn on_desktop() -> bool {
    // Only inspect the desktop name. Never attach or switch desktops.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let mut name = [0u16; 128];
        let mut size = 0;
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut size,
        );
        CloseDesktop(desktop);
        ok != 0
            && String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or_default())
                .eq_ignore_ascii_case("default")
    }
}

#[derive(PartialEq, Copy, Clone)]
pub struct Target {
    pub hwnd: usize,
    pub pid: u32,
    pub edit: Option<usize>,
}

pub fn foreground() -> Result<Target, &'static str> {
    if !on_desktop() {
        return Err(UNKNOWN);
    }
    // SAFETY: borrowed HWND, may be stale; reject lookup failures and re-check after UIA.
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid == 0
            || pid == std::process::id()
        {
            return Err(UNKNOWN);
        }
        Ok(Target {
            hwnd: hwnd as usize,
            edit: focused_control(hwnd, pid),
            pid,
        })
    }
}

fn check(node: &IUIAutomationElement, target: Target) -> Result<(), &'static str> {
    if foreground()? != target {
        return Err(UNKNOWN);
    }
    // SAFETY: live COM references on the capture apartment only.
    unsafe {
        if let Ok(handle) = node.CurrentNativeWindowHandle()
            && !handle.0.is_null()
            && GetAncestor(handle.0, GA_ROOT) as usize != target.hwnd
        {
            return Err(UNKNOWN);
        }
        allow_element(
            node.CurrentProcessId().ok() == Some(target.pid as i32),
            node.CurrentIsPassword().ok().map(|v| v.as_bool()),
        )
    }
}

fn selection(node: &IUIAutomationElement) -> Result<Option<String>, &'static str> {
    // Read selected ranges only, never a control's Value or DocumentRange.
    unsafe {
        let Ok(pattern): Result<IUIAutomationTextPattern, _> =
            node.GetCurrentPatternAs(UIA_TextPatternId)
        else {
            return Ok(None);
        };
        let Ok(ranges) = pattern.GetSelection() else {
            return Ok(None);
        };
        let count = ranges.Length().map_err(|_| UNKNOWN)?;
        if count > 256 {
            return Err("选区过多，请缩小范围。");
        }
        let mut text = String::new();
        for i in 0..count {
            let range = ranges.GetElement(i).map_err(|_| UNKNOWN)?;
            let part = range.GetText(65537).map_err(|_| UNKNOWN)?;
            text.push_str(&part.to_string());
            if text.len() > 262144 || part.len() > 65536 {
                return Err("选区过长，请分段翻译。");
            }
        }
        text.retain(|c| c != '\u{fffc}');
        Ok((!is_blank(&text)).then_some(text))
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn still_focused(
    uia: &IUIAutomation,
    focus: &IUIAutomationElement,
    target: Target,
) -> Result<(), &'static str> {
    // SAFETY: MTA-local live interfaces only.
    unsafe {
        let current = uia.GetFocusedElement().map_err(|_| UNKNOWN)?;
        if !uia
            .CompareElements(focus, &current)
            .map_err(|_| UNKNOWN)?
            .as_bool()
        {
            return Err(UNKNOWN);
        }
        check(&current, target)
    }
}

fn try_uia(
    uia: &IUIAutomation,
    focus: &IUIAutomationElement,
    target: Target,
) -> Result<Option<String>, &'static str> {
    let mut node = focus.clone();
    // SAFETY: all elements live on this capture apartment.
    unsafe {
        let walker = uia.ControlViewWalker().ok();
        for _ in 0..=10 {
            check(&node, target)?;
            if let Some(text) = selection(&node)? {
                still_focused(uia, focus, target)?;
                if !unlocked() {
                    return Err(UNKNOWN);
                }
                return Ok(Some(text));
            }
            let Some(parent) = walker.as_ref().and_then(|w| w.GetParentElement(&node).ok()) else {
                break;
            };
            if parent.CurrentProcessId().ok() != Some(target.pid as i32) {
                break;
            }
            node = parent;
        }
    }
    Ok(None)
}

pub fn capture(
    target: Target,
    mode: &str,
    copy: impl FnOnce(&dyn Fn() -> Result<(), &'static str>) -> Capture,
) -> Capture {
    // SAFETY: only query the foreground process's integrity, keeping its handle alive.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, target.pid) };
    if process.is_null() {
        return Err(UNKNOWN);
    }
    let process = Owned(process);
    let rights = access(process.0)?;
    if !unlocked() || foreground()? != target {
        return Err(UNKNOWN);
    }
    // Native password styles take precedence even if a provider misreports IsPassword.
    if let Some(edit) = target.edit {
        let hwnd = edit as HWND;
        let mut class = [0u16; 64];
        unsafe {
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if n > 0
                && allowed_class(&String::from_utf16_lossy(&class[..n as usize]))
                && GetWindowLongW(hwnd, GWL_STYLE) & ES_PASSWORD != 0
            {
                return Err(PROTECTED);
            }
        }
    }
    // SAFETY: dedicated MTA thread; COM objects drop before the apartment.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| UNKNOWN)?;
        let _apartment = Apartment;
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|_| UNKNOWN)?;
        let focus = uia.GetFocusedElement().map_err(|_| UNKNOWN)?;
        check(&focus, target)?;
        route(
            mode,
            rights,
            || try_uia(&uia, &focus, target),
            || {
                let edit = target.edit.ok_or(MANUAL)?;
                if focus.CurrentNativeWindowHandle().map_err(|_| MANUAL)?.0 as usize != edit {
                    return Err(MANUAL);
                }
                copy(&|| {
                    still_focused(&uia, &focus, target)?;
                    if access(process.0)? != Access::Peer {
                        return Err(UNKNOWN);
                    }
                    Ok(())
                })
            },
        )
    }
}

pub(super) fn focused_control(hwnd: HWND, pid: u32) -> Option<usize> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut owner = 0;
    // SAFETY: query only the current foreground thread. No input queues are attached.
    unsafe {
        if GetGUIThreadInfo(0, &mut info) == 0
            || info.hwndActive != hwnd
            || info.hwndFocus.is_null()
            || info.flags
                & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)
                != 0
            || GetAncestor(info.hwndFocus, GA_ROOT) != hwnd
            || GetWindowThreadProcessId(info.hwndFocus, &mut owner) == 0
            || owner != pid
        {
            return None;
        }
        Some(info.hwndFocus as usize)
    }
}
