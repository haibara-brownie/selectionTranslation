//! Tiny bounded protocol. Only the elevated side sends data. The client may only
//! select one of three capture modes, a single byte each.
pub const MAX_FRAME: usize = 262_400;
pub const REFUSED: &str = "无法核验取词助手身份，已停用。";
pub const STALE: &str = "窗口已切换或选区已过期，请重新按快捷键。";
pub const DISCONNECTED: &str = "取词助手连接中断，请检查授权并重新连接。";
pub const BAD_KEY: &str = "助手需要含 Alt 或 Ctrl 的字母、数字或 F1–F11 组合，请先在快捷键中调整。";
pub const CANCELLED: &str = "已取消授权，普通取词仍可用。";
pub const START_FAILED: &str = "取词助手未能启动，请检查安装位置、账户和组织策略。";
pub fn launch_failure(cancelled: bool) -> &'static str {
    if cancelled { CANCELLED } else { START_FAILED }
}
pub const OCCUPIED: &str = "取词助手无法注册当前翻译快捷键。";

/// How long a captured selection stays valid, measured from the key press.
const FRESH: u64 = crate::policy::CAPTURE.as_millis() as u64 + 400;

pub fn encode_mode(mode: &str) -> u8 {
    match mode {
        "primary" => b'p',
        "clipboard" => b'c',
        _ => b'a',
    }
}
/// The last of the pending mode bytes. Anything else ends the session.
pub fn decode_mode(bytes: &[u8]) -> Result<&'static str, &'static str> {
    let mut mode = Err(REFUSED);
    for byte in bytes {
        mode = Ok(match byte {
            b'p' => "primary",
            b'c' => "clipboard",
            b'a' => "auto",
            _ => return Err(REFUSED),
        });
    }
    mode
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shortcut {
    pub mods: u32,
    pub key: u32,
}

pub fn shortcut(s: &str) -> Result<Shortcut, &'static str> {
    let mut parts = s.split('+').map(|s| s.trim().to_ascii_lowercase());
    let key = parts.next_back().ok_or(BAD_KEY)?;
    let mut mods = 0;
    for part in parts {
        let bit = match part.as_str() {
            "alt" => 1,
            "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => 2,
            "shift" => 4,
            "win" | "super" | "meta" => 8,
            _ => return Err(BAD_KEY),
        };
        if mods & bit != 0 {
            return Err(BAD_KEY);
        }
        mods |= bit;
    }
    if mods & 3 == 0 {
        return Err(BAD_KEY);
    }
    let value = key
        .strip_prefix("key")
        .or_else(|| key.strip_prefix("digit"))
        .unwrap_or(&key);
    let vk = if value.len() == 1 && value.as_bytes()[0].is_ascii_alphanumeric() {
        value.as_bytes()[0].to_ascii_uppercase() as u32
    } else {
        let n = value
            .strip_prefix('f')
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| (1..=11).contains(v))
            .ok_or(BAD_KEY)?;
        111 + n
    };
    Ok(Shortcut { mods, key: vk })
}

pub fn peer(expected: u32, observed: u32, alive: bool) -> Result<(), &'static str> {
    if expected != 0 && expected == observed && alive {
        Ok(())
    } else {
        Err(REFUSED)
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Ready,
    Normal,
    Text(String),
    Error(&'static str),
    Stop(&'static str),
}
pub fn decode(
    bytes: &[u8],
    now: u64,
    current: Option<(u32, usize)>,
) -> Result<Event, &'static str> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(REFUSED);
    }
    let s = std::str::from_utf8(bytes).map_err(|_| REFUSED)?;
    match s {
        "ready" => return Ok(Event::Ready),
        "occupied" => return Ok(Event::Stop(OCCUPIED)),
        "protected" => return Ok(Event::Error(crate::policy::PROTECTED)),
        "unknown" => return Ok(Event::Error(crate::policy::UNKNOWN)),
        "empty" => return Ok(Event::Error(crate::policy::NO_TEXT)),
        "held" => return Ok(Event::Error(crate::policy::HELD)),
        "busy" => return Ok(Event::Error(crate::policy::CLIP_BUSY)),
        "timeout" => return Ok(Event::Stop(crate::policy::TIMEOUT)),
        _ => {}
    }
    let mut parts = s.splitn(5, ' ');
    let kind = parts.next().ok_or(REFUSED)?;
    let stamp = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or(REFUSED)?;
    let pid = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .ok_or(REFUSED)?;
    let hwnd = parts
        .next()
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or(REFUSED)?;
    if pid == 0
        || hwnd == 0
        || current != Some((pid, hwnd))
        || now.checked_sub(stamp).is_none_or(|age| age > FRESH)
    {
        return Ok(Event::Error(STALE));
    }
    match (kind, parts.next()) {
        ("normal", None) => Ok(Event::Normal),
        ("text", Some(text))
            if !crate::policy::is_blank(text) && !text.contains('\0') && text.len() <= 262144 =>
        {
            Ok(Event::Text(text.to_owned()))
        }
        _ => Err(REFUSED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refusal_and_timeout_never_produce_a_translation() {
        assert_eq!(launch_failure(true), CANCELLED);
        assert_eq!(launch_failure(false), START_FAILED);
        for frame in ["empty", "unknown", "protected", "timeout", "occupied"] {
            assert!(matches!(
                decode(frame.as_bytes(), 0, None),
                Ok(Event::Error(_) | Event::Stop(_))
            ));
        }
        assert!(decode(&vec![0; MAX_FRAME + 1], 0, None).is_err());
    }
    #[test]
    fn client_can_only_select_a_mode() {
        for mode in ["auto", "primary", "clipboard"] {
            assert_eq!(decode_mode(&[encode_mode(mode)]), Ok(mode));
        }
        assert_eq!(decode_mode(&[encode_mode("legacy")]), Ok("auto"));
        assert_eq!(decode_mode(b"cap"), Ok("primary"));
        for bad in [&b""[..], b"x", b"p run"] {
            assert_eq!(decode_mode(bad), Err(REFUSED));
        }
    }
    #[test]
    fn default_and_custom_shortcuts_only() {
        assert_eq!(shortcut("Alt+Shift+T"), Ok(Shortcut { mods: 5, key: 84 }));
        assert_eq!(shortcut("Control+KeyG"), Ok(Shortcut { mods: 2, key: 71 }));
        for s in [
            "T",
            "Ctrl+F12",
            "Alt+Alt+T",
            "Alt+T command",
            "Shift+F1",
            "Super+A",
        ] {
            assert!(shortcut(s).is_err());
        }
    }
    #[test]
    fn disconnect_pid_reuse_or_second_process_is_not_a_peer() {
        assert!(peer(10, 10, true).is_ok());
        for (actual, alive) in [(0, true), (11, true), (10, false)] {
            assert!(peer(10, actual, alive).is_err());
        }
    }
    #[test]
    fn discard_stale_foreign_or_malformed_frames() {
        let text = "text 1000 5 11 selected words\nmore".as_bytes();
        assert_eq!(
            decode(text, 1100, Some((5, 11))).unwrap(),
            Event::Text("selected words\nmore".into())
        );
        for (time, window) in [
            (999, None),
            (1000 + FRESH + 1, Some((5, 11))),
            (1100, Some((5, 22))),
            (1100, Some((6, 11))),
        ] {
            assert_eq!(decode(text, time, window), Ok(Event::Error(STALE)));
        }
        for bad in [
            "exec 1000 5 11 foo",
            "text 1000 5 11  ",
            "normal 1000 5 11 extra",
            "ready xyz",
        ] {
            assert!(decode(bad.as_bytes(), 1010, Some((5, 11))).is_err());
        }
        assert_eq!(
            decode(b"timeout", 5, None),
            Ok(Event::Stop(crate::policy::TIMEOUT))
        );
    }
}
