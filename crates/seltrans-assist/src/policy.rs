//! Portable decisions for the Windows UIA and native copy routes.
pub fn is_blank(text: &str) -> bool {
    text.chars().all(|c| {
        c.is_whitespace() || matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}')
    })
}

pub const UNKNOWN: &str = "无法确认窗口权限或焦点，已停止取词。";
pub const PROTECTED: &str = "受保护的输入框，已停止取词。请勿翻译密码或凭据。";
pub const HIGHER: &str = "目标窗口权限更高，无法直接取词。";
pub const MANUAL: &str = "此窗口不支持安全复制。";
pub const CLIP_BUSY: &str = "剪贴板包含其他格式、已变化或正被占用。";
pub const NO_TEXT: &str = "没有读到选中的文字。";
pub const TIMEOUT: &str = "取词超时，已停止自动翻译。";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Peer,
}

pub fn allow_target(
    own: u32,
    target: u32,
    same_user: bool,
    same_session: bool,
) -> Result<Access, &'static str> {
    if target > own {
        return Err(HIGHER);
    }
    // No system/protected/service tokens. A user who already runs both apps
    // elevated is still a peer. This application never requests elevation.
    if !same_user || !same_session || !(0x2000..=0x3000).contains(&own) || target < 0x1000 {
        return Err(UNKNOWN);
    }
    Ok(if own == target {
        Access::Peer
    } else {
        Access::ReadOnly
    })
}

pub fn allow_element(same_process: bool, password: Option<bool>) -> Result<(), &'static str> {
    match (same_process, password) {
        (true, Some(false)) => Ok(()),
        (_, Some(true)) => Err(PROTECTED),
        _ => Err(UNKNOWN),
    }
}

pub type Capture = Result<String, &'static str>;

/// A failed security check is never "no selection". Clipboard mode skips
/// TextPattern, but not UIA checks of the focused element.
pub fn route(
    mode: &str,
    access: Access,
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
    if access != Access::Peer {
        return Err(MANUAL);
    }
    copy()
}

pub fn allowed_class(name: &str) -> bool {
    ["Edit", "RichEdit20W", "RICHEDIT50W", "RichEditD2DPT"]
        .iter()
        .any(|v| v.eq_ignore_ascii_case(name))
}

// EnumClipboardFormats also enumerates the OS's synthesized representations.
// Keep this list closed: RTF, HTML, bitmaps, file drops, private/DLP flags,
// and any unrecognized format rule out automatic copying.
pub fn allow_backup(formats: &[u32]) -> bool {
    formats.is_empty()
        || (formats.contains(&13) && formats.iter().all(|f| matches!(f, 1 | 7 | 13 | 16)))
}

pub fn range(packed: u32) -> Result<(u16, u16), &'static str> {
    let (start, end) = (packed as u16, (packed >> 16) as u16);
    if packed == u32::MAX || start >= end {
        return Err(NO_TEXT);
    }
    Ok((start, end))
}

pub fn fresh(before: u32, after: u32, owner_matches: bool) -> Result<(), &'static str> {
    if before != 0 && after != 0 && before != after && owner_matches {
        Ok(())
    } else {
        Err(CLIP_BUSY)
    }
}

pub fn validate_text(text: String, span: (u16, u16)) -> Capture {
    if is_blank(&text) || text.contains('\u{fffc}') {
        return Err(NO_TEXT);
    }
    let units = usize::from(span.1 - span.0);
    if text.encode_utf16().count() != units
        && text.replace("\r\n", "\n").encode_utf16().count() != units
    {
        return Err(MANUAL);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_identity_before_allowing_peers() {
        for level in [0x2000, 0x3000] {
            assert_eq!(allow_target(level, level, true, true), Ok(Access::Peer));
            assert_eq!(allow_target(level, level, false, true), Err(UNKNOWN));
            assert_eq!(allow_target(level, level, true, false), Err(UNKNOWN));
        }
        assert_eq!(allow_target(0x2000, 0x3000, true, true), Err(HIGHER));
        assert_eq!(allow_target(0x4000, 0x4000, true, true), Err(UNKNOWN));
        assert_eq!(
            allow_target(0x3000, 0x2000, true, true),
            Ok(Access::ReadOnly)
        );
    }

    #[test]
    fn guard_every_element_even_ancestors() {
        assert_eq!(allow_element(true, Some(true)), Err(PROTECTED));
        assert_eq!(allow_element(true, None), Err(UNKNOWN));
        assert_eq!(allow_element(false, Some(false)), Err(UNKNOWN));
        assert!(allow_element(true, Some(false)).is_ok());
    }

    #[test]
    fn modes_keep_their_original_priority() {
        for mode in ["auto", "", "legacy"] {
            assert_eq!(
                route(mode, Access::Peer, || Ok(None), || Ok("复制".into())).unwrap(),
                "复制"
            );
            assert_eq!(
                route(mode, Access::Peer, || Ok(Some("选区".into())), || panic!()).unwrap(),
                "选区"
            );
        }
        assert_eq!(
            route("primary", Access::Peer, || Ok(None), || panic!()),
            Err(NO_TEXT)
        );
        assert_eq!(
            route("clipboard", Access::Peer, || panic!(), || Ok("复制".into())).unwrap(),
            "复制"
        );
    }

    #[test]
    fn never_copy_across_integrity_or_after_security_error() {
        for mode in ["auto", "clipboard"] {
            assert_eq!(
                route(mode, Access::ReadOnly, || Ok(None), || panic!()),
                Err(MANUAL)
            );
        }
        for error in [PROTECTED, UNKNOWN, TIMEOUT] {
            assert_eq!(
                route("auto", Access::Peer, || Err(error), || panic!()),
                Err(error)
            );
        }
    }

    #[test]
    fn refuse_rich_or_mixed_clipboard() {
        assert!(allow_backup(&[]));
        assert!(allow_backup(&[13, 1, 7, 16]));
        for format in [2, 8, 15, 17, 0xc001, 0xc002] {
            assert!(!allow_backup(&[13, format]));
            assert!(!allow_backup(&[format]));
        }
        assert!(!allow_backup(&[16]));
    }

    #[test]
    fn new_sequence_and_exact_owner_required() {
        for (before, after, owner) in [(0, 1, true), (1, 0, true), (42, 42, true), (42, 43, false)]
        {
            assert_eq!(fresh(before, after, owner), Err(CLIP_BUSY));
        }
        assert!(fresh(42, 43, true).is_ok());
    }

    #[test]
    fn native_selection_only_no_terminals_or_empty_ranges() {
        for name in [
            "ConsoleWindowClass",
            "CASCADIA_HOSTING_WINDOW_CLASS",
            "Chrome_RenderWidgetHostHWND",
            "CustomEdit",
        ] {
            assert!(!allowed_class(name));
        }
        assert!(allowed_class("EDIT"));
        assert!(allowed_class("richEdit50W"));
        assert!(range(u32::MAX).is_err());
        assert!(range(4 << 16 | 4).is_err());
        let span = range(6 << 16 | 3).unwrap();
        assert_eq!(validate_text("文🌊".into(), span).unwrap(), "文🌊");
        assert!(validate_text("旧内容更长".into(), span).is_err());
        assert!(validate_text(" \u{200b} ".into(), span).is_err());
    }
}
