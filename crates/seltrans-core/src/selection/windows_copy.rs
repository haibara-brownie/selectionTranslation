//! Direct, synchronous WM_COPY to a verified native edit HWND only.
//! Never use a global keystroke, never poll for the next arbitrary clipboard change.
use super::{Target, foreground};
use seltrans_assist::policy::*;
use std::{ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree, HGLOBAL, HWND, SetLastError},
    System::{DataExchange::*, Memory::*},
    UI::{
        Controls::{EM_GETPASSWORDCHAR, EM_GETSEL},
        WindowsAndMessaging::*,
    },
};

const UNICODE: u32 = 13;

fn send(edit: HWND, msg: u32, deadline: Instant) -> Result<u32, &'static str> {
    let ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(180) as u32;
    if ms == 0 {
        return Err(TIMEOUT);
    }
    let mut result = 0;
    // SAFETY: only fixed edit messages with zero parameters, no pointers across processes.
    if unsafe {
        SendMessageTimeoutW(
            edit,
            msg,
            0,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            ms,
            &mut result,
        )
    } == 0
    {
        return Err(TIMEOUT);
    }
    Ok(result as u32)
}

fn span(target: Target, edit: HWND, deadline: Instant) -> Result<(u16, u16), &'static str> {
    if foreground()? != target {
        return Err(UNKNOWN);
    }
    let mut name = [0u16; 64];
    // SAFETY: the handle must still identify a focused, visible, Unicode native edit.
    unsafe {
        let n = GetClassNameW(edit, name.as_mut_ptr(), name.len() as i32);
        if n <= 0
            || !allowed_class(&String::from_utf16_lossy(&name[..n as usize]))
            || IsWindowUnicode(edit) == 0
        {
            return Err(MANUAL);
        }
        let style = GetWindowLongW(edit, GWL_STYLE);
        if style & WS_VISIBLE as i32 == 0 || style & WS_DISABLED as i32 != 0 {
            return Err(MANUAL);
        }
        if style & ES_PASSWORD != 0 || send(edit, EM_GETPASSWORDCHAR, deadline)? != 0 {
            return Err(PROTECTED);
        }
    }
    range(send(edit, EM_GETSEL, deadline)?)
}

struct Owner(HWND);
impl Owner {
    fn new() -> Result<Self, &'static str> {
        // A private message-only window lets SetClipboardData restore a preallocated
        // block without a second unlock/reopen race. It is never shown or activated.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                null_mut(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if hwnd.is_null() {
            Err(CLIP_BUSY)
        } else {
            Ok(Self(hwnd))
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

struct Locked;
impl Locked {
    fn open(owner: &Owner) -> Result<Self, &'static str> {
        if unsafe { OpenClipboard(owner.0) } == 0 {
            Err(CLIP_BUSY)
        } else {
            Ok(Self)
        }
    }
    fn backup(&self) -> Result<Option<Block>, &'static str> {
        let mut formats = Vec::new();
        let mut last = 0;
        loop {
            unsafe {
                SetLastError(0);
                last = EnumClipboardFormats(last);
                if last == 0 {
                    if GetLastError() != 0 {
                        return Err(CLIP_BUSY);
                    }
                    break;
                }
            }
            formats.push(last);
            if formats.len() > 4 {
                return Err(CLIP_BUSY);
            }
        }
        if !allow_backup(&formats) {
            return Err(CLIP_BUSY);
        }
        if formats.is_empty() {
            return Ok(None);
        }
        let units = self.units()?;
        Block::new(&units).map(Some)
    }
    fn units(&self) -> Result<Vec<u16>, &'static str> {
        // SAFETY: the clipboard stays locked. Bound untrusted memory by GlobalSize,
        // require a terminator inside the allocation, and never log its contents.
        unsafe {
            let handle = GetClipboardData(UNICODE);
            if handle.is_null() {
                return Err(CLIP_BUSY);
            }
            let bytes = GlobalSize(handle);
            if !(2..=1_048_576).contains(&bytes) || !bytes.is_multiple_of(2) {
                return Err(CLIP_BUSY);
            }
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return Err(CLIP_BUSY);
            }
            let units = std::slice::from_raw_parts(ptr, bytes / 2);
            let copy = units
                .iter()
                .position(|n| *n == 0)
                .map(|i| units[..=i].to_vec());
            GlobalUnlock(handle);
            copy.ok_or(CLIP_BUSY)
        }
    }
    fn restore(&self, mut backup: Option<Block>) -> Result<(), &'static str> {
        const FAILED: &str = "剪贴板还原失败，已停止翻译。";
        // SAFETY: while holding the same lock as the owner/sequence verification.
        unsafe {
            if EmptyClipboard() == 0 {
                return Err(FAILED);
            }
            if let Some(block) = backup.as_mut() {
                if SetClipboardData(UNICODE, block.0).is_null() {
                    return Err(FAILED);
                }
                block.0 = null_mut(); // ownership transferred to Windows
            }
        }
        Ok(())
    }
}
impl Drop for Locked {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
struct Block(HGLOBAL);
impl Block {
    fn new(units: &[u16]) -> Result<Self, &'static str> {
        unsafe {
            let block = Self(GlobalAlloc(GMEM_MOVEABLE, size_of_val(units)));
            if block.0.is_null() {
                return Err(CLIP_BUSY);
            }
            let dest = GlobalLock(block.0).cast::<u16>();
            if dest.is_null() {
                return Err(CLIP_BUSY);
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), dest, units.len());
            GlobalUnlock(block.0);
            Ok(block)
        }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub(super) fn copy(
    target: Target,
    deadline: Instant,
    verify: impl Fn() -> Result<(), &'static str>,
) -> Capture {
    let edit = target.edit.ok_or(MANUAL)? as HWND;
    verify()?;
    let selected = span(target, edit, deadline)?;
    let owner = Owner::new()?;
    let before = sequence();
    if before == 0 {
        return Err(CLIP_BUSY);
    }
    let backup = Locked::open(&owner)?.backup()?;
    verify()?;
    if selected != span(target, edit, deadline)? || foreground()? != target {
        return Err(UNKNOWN);
    }
    if !seltrans_assist::access::unlocked() || sequence() != before {
        return Err(CLIP_BUSY);
    }
    send(edit, WM_COPY, deadline)?;
    let after = sequence();
    // Nothing is read or restored after a missed copy, loss of ownership, or
    // concurrent clipboard update. No stale-content comparison as a substitute.
    let locked = Locked::open(&owner)?;
    fresh(before, after, unsafe { GetClipboardOwner() } == edit)?;
    if sequence() != after {
        return Err(CLIP_BUSY);
    }
    let result = locked.units();
    if sequence() != after || unsafe { GetClipboardOwner() } != edit {
        return Err(CLIP_BUSY);
    }
    locked.restore(backup)?;
    drop(locked);
    verify()?;
    if selected != span(target, edit, deadline)? || foreground()? != target {
        return Err(UNKNOWN);
    }
    let units = result?;
    validate_text(
        String::from_utf16(&units[..units.len() - 1]).map_err(|_| MANUAL)?,
        selected,
    )
}
