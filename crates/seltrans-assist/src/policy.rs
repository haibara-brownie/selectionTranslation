//! Portable decisions for the Windows UIA and copy routes.
use std::time::Duration;

pub fn is_blank(text: &str) -> bool {
    text.chars().all(|c| {
        c.is_whitespace() || matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}')
    })
}

pub const UNKNOWN: &str = "无法确认窗口权限或焦点，已停止取词。";
pub const PROTECTED: &str = "受保护的输入框，已停止取词。请勿翻译密码或凭据。";
pub const HIGHER: &str = "目标窗口权限更高，无法直接取词。";
pub const CLIP_BUSY: &str = "剪贴板正被占用，或其中的内容无法备份，已停止取词。";
pub const HELD: &str = "请松开快捷键后再试。";
pub const NO_TEXT: &str = "没有读到选中的文字。";
pub const TIMEOUT: &str = "取词超时，已停止自动翻译。";

/// One budget for the whole capture. The copy route reserves time to restore the clipboard.
pub const CAPTURE: Duration = Duration::from_millis(2500);

pub const MEDIUM: u32 = 0x2000;
pub const HIGH: u32 = 0x3000;

/// May this process read from, and send a copy key to, the target?
/// Equal or lower integrity only, which is also what UIPI allows. Lower covers
/// AppContainer (Store) apps, and every normal app when UAC is turned off.
pub fn allow_target(
    own: u32,
    target: u32,
    same_user: bool,
    same_session: bool,
) -> Result<(), &'static str> {
    if target > own {
        return Err(HIGHER);
    }
    if !same_user || !same_session || !(MEDIUM..=HIGH).contains(&own) || target < 0x1000 {
        return Err(UNKNOWN);
    }
    Ok(())
}

/// The elevated helper serves only windows that the normal client cannot reach.
pub fn helper_serves(target: u32) -> bool {
    target > MEDIUM
}

pub fn allow_element(trusted: bool, password: Option<bool>) -> Result<(), &'static str> {
    match (trusted, password) {
        (true, Some(false)) => Ok(()),
        (_, Some(true)) => Err(PROTECTED),
        _ => Err(UNKNOWN),
    }
}

pub type Capture = Result<String, &'static str>;

/// A failed security check is never "no selection". Clipboard mode skips
/// TextPattern, but not the checks of the focused element.
pub fn route(
    mode: &str,
    uia: impl FnOnce() -> Result<Option<String>, &'static str>,
    copy: impl FnOnce() -> Capture,
) -> Capture {
    if mode != "clipboard" {
        if let Some(text) = uia()? {
            return Ok(text);
        }
        if mode == "primary" {
            return Err(NO_TEXT);
        }
    }
    copy()
}

/// Native and framework-wrapped edits, such as `WindowsForms10.EDIT.app.0.1`.
/// ES_PASSWORD has a different meaning for other window classes.
pub fn edit_class(name: &str) -> bool {
    name.to_ascii_lowercase().contains("edit")
}

/// Ctrl+C interrupts the running command here when nothing is selected.
/// These all copy with Ctrl+Insert.
pub fn terminal_class(name: &str) -> bool {
    [
        "ConsoleWindowClass",
        "PseudoConsoleWindow",
        "CASCADIA_HOSTING_WINDOW_CLASS",
        "VirtualConsoleClass",
        "mintty",
        "PuTTY",
        "KiTTY",
        "org.wezfurlong.wezterm",
    ]
    .iter()
    .any(|v| v.eq_ignore_ascii_case(name))
}

/// Formats to save, in their original order, before the clipboard is borrowed.
///
/// Memory-backed formats and bitmap handles can be duplicated. Windows rebuilds the
/// other image formats, and the ANSI variants of Unicode text, from what is kept.
/// Of the image formats only the original is saved. Windows shifts the pixels when it
/// converts a bitmap to a DIB and back.
/// `None` means that there is content, but nothing that could be put back.
pub fn backup_formats(formats: &[u32]) -> Option<Vec<u32>> {
    let has_unicode = formats.contains(&13);
    let image = formats.iter().find(|f| matches!(f, 2 | 8 | 17)).copied();
    let keep: Vec<u32> = formats
        .iter()
        .copied()
        .filter(|f| match f {
            1 | 7 => !has_unicode,
            2 | 8 | 17 => image == Some(*f),
            4..=6 | 10..=13 | 15 | 16 => true,
            0xC000..=0xFFFF => true,
            _ => false,
        })
        .collect();
    // A locale alone describes text that is not there.
    (formats.is_empty() || keep.iter().any(|f| *f != 16)).then_some(keep)
}

/// OLE bookkeeping that is only meaningful while its owner still holds the clipboard.
pub fn transient_format(name: &str) -> bool {
    [
        "DataObject",
        "Ole Private Data",
        "Embed Source",
        "Embedded Object",
        "Link Source",
        "Link Source Descriptor",
        "Object Descriptor",
        "ObjectLink",
        "OwnerLink",
        "Native",
    ]
    .iter()
    .any(|v| v.eq_ignore_ascii_case(name))
}

/// Letters, digits, punctuation, navigation and F-keys: everything that would
/// auto-repeat into the target once the modifiers of the shortcut are lifted.
pub fn typing_key(vk: u32) -> bool {
    matches!(vk, 0x20..=0x5A | 0x60..=0x87 | 0xBA..=0xC0 | 0xDB..=0xE2)
}

/// Text from the copy route. Embedded objects are dropped, as in the UIA route.
pub fn clean_text(mut text: String) -> Capture {
    text.retain(|c| c != '\u{fffc}');
    if is_blank(&text) {
        return Err(NO_TEXT);
    }
    if text.len() > 262_144 {
        return Err("选区过长，请分段翻译。");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_equal_or_lower_integrity_of_the_same_user_only() {
        for (own, target) in [
            (MEDIUM, MEDIUM),
            (HIGH, HIGH),
            (MEDIUM, 0x1000), // Store apps
            (HIGH, MEDIUM),   // UAC turned off
        ] {
            assert_eq!(allow_target(own, target, true, true), Ok(()));
            assert_eq!(allow_target(own, target, false, true), Err(UNKNOWN));
            assert_eq!(allow_target(own, target, true, false), Err(UNKNOWN));
        }
        assert_eq!(allow_target(MEDIUM, HIGH, true, true), Err(HIGHER));
        assert_eq!(allow_target(HIGH, 0x4000, true, true), Err(HIGHER));
        assert_eq!(allow_target(0x4000, 0x4000, true, true), Err(UNKNOWN));
    }

    #[test]
    fn helper_leaves_normal_windows_to_the_client() {
        assert!(helper_serves(HIGH) && helper_serves(MEDIUM + 0x100));
        assert!(!helper_serves(MEDIUM) && !helper_serves(0x1000));
    }

    #[test]
    fn guard_every_element_even_ancestors() {
        assert_eq!(allow_element(true, Some(true)), Err(PROTECTED));
        assert_eq!(allow_element(false, Some(true)), Err(PROTECTED));
        assert_eq!(allow_element(true, None), Err(UNKNOWN));
        assert_eq!(allow_element(false, Some(false)), Err(UNKNOWN));
        assert!(allow_element(true, Some(false)).is_ok());
    }

    #[test]
    fn modes_keep_their_original_priority() {
        for mode in ["auto", "", "legacy"] {
            assert_eq!(
                route(mode, || Ok(None), || Ok("复制".into())).unwrap(),
                "复制"
            );
            assert_eq!(
                route(mode, || Ok(Some("选区".into())), || panic!()).unwrap(),
                "选区"
            );
        }
        assert_eq!(route("primary", || Ok(None), || panic!()), Err(NO_TEXT));
        assert_eq!(
            route("clipboard", || panic!(), || Ok("复制".into())).unwrap(),
            "复制"
        );
        for error in [PROTECTED, UNKNOWN, TIMEOUT] {
            assert_eq!(route("auto", || Err(error), || panic!()), Err(error));
        }
    }

    #[test]
    fn keep_everything_that_can_be_restored() {
        assert_eq!(backup_formats(&[]), Some(vec![]));
        // Plain text: ANSI, OEM text are synthesized again from Unicode.
        assert_eq!(backup_formats(&[13, 16, 1, 7]), Some(vec![13, 16]));
        assert_eq!(backup_formats(&[1, 16, 7]), Some(vec![1, 16, 7]));
        // Image: only the original, which is listed first.
        assert_eq!(backup_formats(&[2, 8, 17]), Some(vec![2]));
        assert_eq!(backup_formats(&[8, 2, 17]), Some(vec![8]));
        assert_eq!(backup_formats(&[17, 2, 8]), Some(vec![17]));
        // Copied files, and HTML with rich text.
        assert_eq!(backup_formats(&[0xC010, 15]), Some(vec![0xC010, 15]));
        assert_eq!(
            backup_formats(&[13, 0xC001, 0xC002, 16]),
            Some(vec![13, 0xC001, 0xC002, 16])
        );
        // A metafile, or private handles, could not be put back.
        assert_eq!(backup_formats(&[14, 3]), None);
        assert_eq!(backup_formats(&[0x0201]), None);
        assert_eq!(backup_formats(&[16]), None);
    }

    #[test]
    fn never_interrupt_a_terminal() {
        for name in ["ConsoleWindowClass", "cascadia_hosting_window_class"] {
            assert!(terminal_class(name));
        }
        for name in ["Chrome_WidgetWin_1", "Notepad", ""] {
            assert!(!terminal_class(name));
        }
    }

    #[test]
    fn recognize_wrapped_edit_controls() {
        for name in ["Edit", "RICHEDIT50W", "WindowsForms10.EDIT.app.0.141b42a"] {
            assert!(edit_class(name));
        }
        assert!(!edit_class("Button"));
    }

    #[test]
    fn wait_for_typing_keys_not_modifiers() {
        for vk in [0x54, 0x31, 0x70, 0xBC, 0x20] {
            assert!(typing_key(vk));
        }
        // Shift, Ctrl, Alt, Win, mouse buttons, toggles.
        for vk in [0x10, 0x11, 0x12, 0x5B, 0x5C, 0x01, 0x14, 0x90, 0xA0, 0xA5] {
            assert!(!typing_key(vk));
        }
    }

    #[test]
    fn copied_text_is_checked() {
        assert_eq!(clean_text("文🌊\u{fffc}".into()).unwrap(), "文🌊");
        assert_eq!(clean_text(" \u{200b}\u{fffc}".into()), Err(NO_TEXT));
        assert!(clean_text("a".repeat(262_145)).is_err());
    }
}
