//! Copy the selection with the keyboard, then put the clipboard back.
//!
//! The fallback for controls without a UIA selection: WinForms, many Chromium pages,
//! consoles. Used by the client for normal windows and by the helper for elevated ones.
//! UIPI drops the keys if the target has higher integrity, so the caller checks first.
use crate::{
    access::{Target, class_name, foreground, unlocked},
    policy::*,
    trust::wide,
};
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree, HGLOBAL, HWND, SetLastError},
    Graphics::Gdi::{DeleteObject, GetObjectType, HBITMAP, OBJ_BITMAP},
    System::{DataExchange::*, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Kept back from the capture budget for restoring the clipboard.
const RESERVE: Duration = Duration::from_millis(200);
/// Larger clipboards are refused instead of being lost.
const MAX_BACKUP: usize = 128 << 20;
const MAX_TEXT: usize = 1 << 20;
const TICK: Duration = Duration::from_millis(15);

// ---------------------------------------------------------------- keyboard

/// Unassigned key. Pressed while Alt or Win is down, it keeps the release of that
/// modifier from opening the menu bar or the Start menu.
const MASK: u16 = 0xE8;
const MODIFIERS: [u16; 8] = [
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];

fn down(vk: u16) -> bool {
    // SAFETY: reads the state of one key.
    unsafe { GetAsyncKeyState(vk.into()) < 0 }
}

fn key(vk: u16, up: bool) -> INPUT {
    // Right-hand modifiers and Insert are extended keys. Without the flag, Insert
    // is the numeric keypad key and types a digit when Num Lock is on.
    let extended = matches!(vk, VK_INSERT | VK_RCONTROL | VK_RMENU | VK_LWIN | VK_RWIN);
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                // SAFETY: pure lookup. Some programs read the scan code only.
                wScan: unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: if extended { KEYEVENTF_EXTENDEDKEY } else { 0 }
                    | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// One batch, so that real input cannot be interleaved.
fn send(keys: &[INPUT]) -> bool {
    // SAFETY: pointer, length and element size describe the same live slice.
    unsafe {
        SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32) as usize
            == keys.len()
    }
}

/// The user is still holding the shortcut. Lifting its modifiers while the letter is
/// down would make the letter repeat into the document, over the selection. Wait for
/// the letter first, and only then lift modifiers that are still held.
fn release_shortcut(deadline: Instant) -> Result<(), &'static str> {
    if MODIFIERS[4..].iter().any(|vk| down(*vk)) {
        send(&[key(MASK, false), key(MASK, true)]);
    }
    let patience = deadline.min(Instant::now() + Duration::from_millis(900));
    while (0x20..=0xE2).any(|vk| typing_key(vk) && down(vk as u16)) {
        if Instant::now() >= patience {
            return Err(HELD);
        }
        std::thread::sleep(TICK);
    }
    let patience = deadline.min(Instant::now() + Duration::from_millis(150));
    while Instant::now() < patience && MODIFIERS.iter().any(|vk| down(*vk)) {
        std::thread::sleep(TICK);
    }
    let held: Vec<_> = MODIFIERS
        .iter()
        .filter(|vk| down(**vk))
        .map(|vk| key(*vk, true))
        .collect();
    if !held.is_empty() {
        let mut keys = vec![key(MASK, false), key(MASK, true)];
        keys.extend(held);
        if !send(&keys) {
            return Err(UNKNOWN);
        }
    }
    // Let the target process the releases before the next key.
    std::thread::sleep(Duration::from_millis(30));
    Ok(())
}

// --------------------------------------------------------------- clipboard

/// Message-only window that owns the clipboard while it is restored. Never shown.
struct Owner(HWND);
impl Owner {
    fn new() -> Result<Self, &'static str> {
        // SAFETY: system class, no callbacks or pointers of ours.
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
        // SAFETY: created by this thread.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

struct Block(HGLOBAL);
impl Block {
    fn new(data: &[u8]) -> Option<Self> {
        // SAFETY: the new block is at least as large as the source and not shared yet.
        unsafe {
            let block = Self(GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)));
            let dest = GlobalLock(block.0).cast::<u8>();
            if dest.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), dest, data.len());
            GlobalUnlock(block.0);
            Some(block)
        }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: still ours, ownership was not transferred.
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

struct Bitmap(HBITMAP);
impl Bitmap {
    fn copy(source: HBITMAP) -> Option<Self> {
        // SAFETY: the type is checked first. The copy does not depend on the source.
        unsafe {
            if source.is_null() || GetObjectType(source) != OBJ_BITMAP as u32 {
                return None;
            }
            let copy = CopyImage(source, IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION);
            (!copy.is_null()).then_some(Self(copy))
        }
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: created by CopyImage and never selected into a device context.
        unsafe {
            DeleteObject(self.0);
        }
    }
}

const BITMAP: u32 = 2;
enum Content {
    Memory(Vec<u8>),
    Bitmap(Bitmap),
}
type Saved = Vec<(u32, Content)>;

struct Locked;
impl Locked {
    /// Clipboard managers and input methods hold it briefly all the time.
    fn open(owner: &Owner, deadline: Instant) -> Result<Self, &'static str> {
        loop {
            // SAFETY: a live window of this thread.
            if unsafe { OpenClipboard(owner.0) } != 0 {
                return Ok(Self);
            }
            if Instant::now() >= deadline {
                return Err(CLIP_BUSY);
            }
            std::thread::sleep(TICK);
        }
    }

    fn formats(&self) -> Result<Vec<u32>, &'static str> {
        let mut formats = Vec::new();
        let mut last = 0;
        loop {
            // SAFETY: the clipboard is open.
            unsafe {
                SetLastError(0);
                last = EnumClipboardFormats(last);
                if last == 0 {
                    return if GetLastError() == 0 {
                        Ok(formats)
                    } else {
                        Err(CLIP_BUSY)
                    };
                }
            }
            formats.push(last);
        }
    }

    /// `None` if the format cannot be rendered. `limit` bounds the copied size.
    fn bytes(&self, format: u32, limit: usize) -> Result<Option<Vec<u8>>, &'static str> {
        // SAFETY: only memory-backed formats are requested. The clipboard stays open,
        // and the block is read within the size reported by the system.
        unsafe {
            let handle = GetClipboardData(format);
            // Never treat a GDI handle as memory.
            if handle.is_null() || GetObjectType(handle) != 0 {
                return Ok(None);
            }
            let len = GlobalSize(handle);
            if len > limit {
                return Err(CLIP_BUSY);
            }
            let ptr = GlobalLock(handle).cast::<u8>();
            if len == 0 || ptr.is_null() {
                return Ok(None);
            }
            let data = std::slice::from_raw_parts(ptr, len).to_vec();
            GlobalUnlock(handle);
            Ok(Some(data))
        }
    }

    fn text(&self) -> Result<Option<String>, &'static str> {
        const UNICODE: u32 = 13;
        Ok(self.bytes(UNICODE, MAX_TEXT)?.map(|data| {
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .take_while(|c| *c != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }))
    }

    fn backup(&self, deadline: Instant) -> Result<Saved, &'static str> {
        // OLE leaves its bookkeeping behind even on a cleared clipboard.
        let mut present = self.formats()?;
        present.retain(|f| !transient_format(&format_name(*f)));
        let wanted = backup_formats(&present).ok_or(CLIP_BUSY)?;
        let (mut saved, mut size) = (Vec::new(), 0);
        for format in &wanted {
            // The owner may render each format on demand.
            if Instant::now() >= deadline {
                return Err(CLIP_BUSY);
            }
            if *format == BITMAP {
                // SAFETY: the clipboard is open, the handle is only copied.
                if let Some(copy) = Bitmap::copy(unsafe { GetClipboardData(BITMAP) }) {
                    saved.push((BITMAP, Content::Bitmap(copy)));
                }
            } else if let Some(data) = self.bytes(*format, MAX_BACKUP - size)? {
                size += data.len();
                saved.push((*format, Content::Memory(data)));
            }
        }
        if saved.is_empty() && !wanted.is_empty() {
            return Err(CLIP_BUSY);
        }
        Ok(saved)
    }

    fn restore(&self, saved: &Saved) -> bool {
        // SAFETY: the clipboard is open with our window as the owner. A block belongs
        // to Windows once SetClipboardData succeeds.
        unsafe {
            if EmptyClipboard() == 0 {
                return false;
            }
            let put = |format: u32, data: &[u8]| {
                Block::new(data).is_some_and(|mut block| {
                    let ok = !SetClipboardData(format, block.0).is_null();
                    if ok {
                        block.0 = null_mut();
                    }
                    ok
                })
            };
            let mut ok = true;
            for (format, content) in saved {
                ok &= match content {
                    Content::Memory(data) => put(*format, data),
                    // Hand over another copy, `saved` keeps its own.
                    Content::Bitmap(bitmap) => Bitmap::copy(bitmap.0).is_some_and(|copy| {
                        let ok = !SetClipboardData(*format, copy.0).is_null();
                        if ok {
                            std::mem::forget(copy);
                        }
                        ok
                    }),
                };
            }
            // This content is in the clipboard history already. Do not list it twice.
            if !saved.is_empty() {
                for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
                    let format = RegisterClipboardFormatW(wide(name).as_ptr());
                    if format != 0 && !saved.iter().any(|(f, _)| *f == format) {
                        put(format, &0u32.to_le_bytes());
                    }
                }
            }
            ok
        }
    }
}
impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: opened by this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

fn format_name(format: u32) -> String {
    let mut name = [0u16; 128];
    // SAFETY: bounded output buffer. Returns 0 for predefined formats.
    let n = unsafe { GetClipboardFormatNameW(format, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

fn sequence() -> u32 {
    // SAFETY: reads a counter. 0 means no access to the clipboard.
    unsafe { GetClipboardSequenceNumber() }
}

fn owner() -> usize {
    // SAFETY: the handle is only compared.
    unsafe { GetClipboardOwner() as usize }
}

/// Wait for a new clipboard, then until its writer is done. Some programs write
/// plain text first and replace it with richer formats.
fn changed(before: u32, wait: Duration, deadline: Instant) -> Option<u32> {
    let end = deadline.min(Instant::now() + wait);
    while sequence() == before {
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(TICK);
    }
    loop {
        let seen = sequence();
        std::thread::sleep(TICK * 3);
        if sequence() == seen || Instant::now() >= deadline {
            return Some(seen);
        }
    }
}

/// `verify` runs right before each key press and must fail if the focus has moved.
pub(crate) fn copy(
    target: Target,
    deadline: Instant,
    verify: &dyn Fn() -> Result<(), &'static str>,
) -> Capture {
    let limit = deadline.checked_sub(RESERVE).ok_or(TIMEOUT)?;
    release_shortcut(limit)?;
    let owner_window = Owner::new()?;
    let before = sequence();
    if before == 0 {
        return Err(CLIP_BUSY);
    }
    let saved = Locked::open(&owner_window, limit)?.backup(limit)?;

    // Ctrl+Insert first: it copies in terminals too, and is rarely bound otherwise.
    let mut attempts = vec![(VK_INSERT, Duration::from_millis(300))];
    if !terminal_class(&class_name(target.hwnd)) {
        attempts.push((VK_C, Duration::from_millis(900)));
    }
    let mut captured = None;
    for (vk, wait) in attempts {
        verify()?;
        if foreground()? != target || !unlocked() {
            return Err(UNKNOWN);
        }
        if sequence() != before {
            return Err(CLIP_BUSY);
        }
        if !send(&[
            key(VK_LCONTROL, false),
            key(vk, false),
            key(vk, true),
            key(VK_LCONTROL, true),
        ]) {
            return Err(UNKNOWN);
        }
        if let Some(after) = changed(before, wait, limit) {
            captured = Some(after);
            break;
        }
    }
    let Some(after) = captured else {
        return Err(NO_TEXT);
    };
    let writer = owner();
    let locked = Locked::open(&owner_window, deadline)?;
    let text = locked.text();
    // Leave the clipboard alone if someone else has written to it since.
    let ours = sequence() == after || (writer != 0 && owner() == writer);
    if ours && !locked.restore(&saved) {
        return Err("剪贴板还原失败，已停止翻译。");
    }
    drop(locked);
    if !ours {
        return Err(CLIP_BUSY);
    }
    clean_text(text?.ok_or(NO_TEXT)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses the real clipboard, so it is not part of the default run:
    /// `cargo test -p seltrans-assist --lib -- --ignored`
    #[test]
    #[ignore = "replaces the clipboard for a moment"]
    fn restore_every_saved_format() {
        let deadline = Instant::now() + Duration::from_secs(2);
        let window = Owner::new().unwrap();
        // SAFETY: registers a name.
        let html = unsafe { RegisterClipboardFormatW(windows_sys::w!("HTML Format")) };
        let original = Locked::open(&window, deadline)
            .unwrap()
            .backup(deadline)
            .unwrap();
        let text: Vec<u8> = "原文\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let sample = vec![
            (13, Content::Memory(text)),
            (html, Content::Memory(b"<b>rich</b>\0".to_vec())),
        ];
        assert!(Locked::open(&window, deadline).unwrap().restore(&sample));
        let locked = Locked::open(&window, deadline).unwrap();
        let saved = locked.backup(deadline).unwrap();
        assert_eq!(locked.text().unwrap().as_deref(), Some("原文"));
        assert!(locked.restore(&original));
        for (format, content) in &sample {
            let found = saved.iter().find(|(f, _)| f == format).unwrap();
            match (&found.1, content) {
                (Content::Memory(found), Content::Memory(data)) => assert!(found.starts_with(data)),
                _ => panic!("wrong kind"),
            }
        }
    }
}
