//! Portable task definitions and lifecycle decisions, shared with offline tests.
use crate::protocol::shortcut;
pub const POLICY: &str = "任务计划程序拒绝操作或不可用，请检查登录权限及组织策略。";
pub const UNSAFE: &str = "登录任务身份、路径或权限不符合要求，未启动。请由管理员核对同名任务。";
pub const PARTIAL: &str = "助手的系统任务不完整、已禁用或快捷键已改变，请修复或卸载。";
pub const ACCOUNT: &str = "需要用当前登录的管理员账户安装，不能借用其他账户的密码。";
pub const MISSING: &str = "当前位置没有助手文件。请用最新的 Windows 安装包重装，安装位置保持默认。";
pub const SOURCE: &str = "Seltrans.UserLogin.v1";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Role {
    Tray,
    Reader,
}
impl Role {
    pub fn name(self, sid: &str) -> String {
        format!(
            "Seltrans {} - {sid}",
            if self == Self::Tray {
                "Login"
            } else {
                "Selection Reader"
            }
        )
    }
    fn level(self) -> &'static str {
        if self == Self::Tray {
            "LeastPrivilege"
        } else {
            "HighestAvailable"
        }
    }
    fn file(self) -> &'static str {
        if self == Self::Tray {
            "seltrans.exe"
        } else {
            "seltrans-assist.exe"
        }
    }
}

/// The account a task name belongs to, for cleanup when the program is uninstalled.
pub fn task_owner(name: &str) -> Option<(Role, &str)> {
    [Role::Reader, Role::Tray].into_iter().find_map(|role| {
        let sid = name.strip_prefix(role.name("").as_str())?;
        valid_sid(sid).then_some((role, sid))
    })
}
fn valid_sid(sid: &str) -> bool {
    sid.strip_prefix("S-1-")
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Grant {
    Off,
    Incomplete,
    Installed,
}

pub fn state(tray: bool, reader: bool, valid: bool) -> Grant {
    match (tray, reader, valid) {
        (false, false, _) => Grant::Off,
        (true, true, true) => Grant::Installed,
        _ => Grant::Incomplete,
    }
}
pub fn validate_key(key: &str) -> Result<(), &'static str> {
    shortcut(key)?;
    if key.len() > 64 || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+') {
        return Err(crate::protocol::BAD_KEY);
    }
    Ok(())
}

pub fn descriptor(sid: &str) -> String {
    format!("O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;{sid})")
}
pub fn definition(role: Role, sid: &str, dir: &str, key: &str) -> Result<String, &'static str> {
    validate_key(key)?;
    if !valid_sid(sid) || dir.contains(['<', '>', '%', '$', '"']) {
        return Err(UNSAFE);
    }
    let dir = dir.replace('&', "&amp;");
    let (trigger, args, desc) = match role {
        Role::Tray => (
            format!("<LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>"),
            "tray --login".into(),
            "划词翻译 · 本人登录后启动普通权限托盘",
        ),
        Role::Reader => (
            String::new(),
            format!("--reader {key}"),
            "划词翻译 · 安装后仅在热键触发时读取管理员窗口选区，退出主程序即停止",
        ),
    };
    let level = role.level();
    let file = role.file();
    Ok(format!(
        r#"<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Source>{SOURCE}</Source><Description>{desc}</Description></RegistrationInfo>
<Triggers>{trigger}</Triggers>
<Principals><Principal id="Owner"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowStartOnDemand>true</AllowStartOnDemand><Enabled>true</Enabled><Hidden>false</Hidden><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>
<Actions Context="Owner"><Exec><Command>{dir}\{file}</Command><Arguments>{args}</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    ))
}

/// Only a previously deployed, fixed application action can be repaired or removed.
/// Return false for a recognized but disabled/outdated pair, Err for foreign tasks.
///
/// Task Scheduler stores the SID in the logon trigger as DOMAIN\user. `account` is
/// that name for the same SID, so both spellings identify only the current user.
pub fn inspect(
    xml: &str,
    role: Role,
    sid: &str,
    account: Option<&str>,
    dir: &str,
    key: &str,
) -> Result<bool, &'static str> {
    use roxmltree::Node;
    fn child<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
        n.children().find(|c| c.has_tag_name(name))
    }
    fn value<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
        child(n, name)?.text()
    }
    let owner = |user: Option<&str>| {
        user.is_some_and(|u| {
            u == sid || account.is_some_and(|a| a.to_lowercase() == u.to_lowercase())
        })
    };
    let doc = roxmltree::Document::parse(xml).map_err(|_| UNSAFE)?;
    let root = doc.root_element();
    let reg = child(root, "RegistrationInfo").ok_or(UNSAFE)?;
    let principals = child(root, "Principals").ok_or(UNSAFE)?;
    let principal = child(principals, "Principal").ok_or(UNSAFE)?;
    let actions = child(root, "Actions").ok_or(UNSAFE)?;
    let action = child(actions, "Exec").ok_or(UNSAFE)?;
    let args = value(action, "Arguments").ok_or(UNSAFE)?;
    let expected = format!("{dir}\\{}", role.file());
    if !root.has_tag_name("Task")
        || value(reg, "Source") != Some(SOURCE)
        || principals.children().filter(Node::is_element).count() != 1
        || !owner(value(principal, "UserId"))
        || actions.children().filter(Node::is_element).count() != 1
        || !value(action, "Command").is_some_and(|s| s.eq_ignore_ascii_case(&expected))
        || !value(action, "WorkingDirectory").is_some_and(|s| s.eq_ignore_ascii_case(dir))
    {
        return Err(UNSAFE);
    }
    let matches_key = match role {
        Role::Tray if args == "tray --login" => true,
        Role::Reader => {
            let existing = args.strip_prefix("--reader ").ok_or(UNSAFE)?;
            validate_key(existing).map_err(|_| UNSAFE)?;
            existing == key
        }
        _ => return Err(UNSAFE),
    };
    let triggers: Vec<_> = child(root, "Triggers")
        .into_iter()
        .flat_map(|t| t.children())
        .filter(Node::is_element)
        .collect();
    let valid_trigger = match (role, triggers.as_slice()) {
        (Role::Reader, []) => true,
        (Role::Tray, [t]) => {
            t.has_tag_name("LogonTrigger")
                && owner(value(*t, "UserId"))
                && value(*t, "Enabled") != Some("false")
                && child(*t, "Repetition").is_none()
        }
        _ => false,
    };
    let settings = child(root, "Settings").ok_or(UNSAFE)?;
    Ok(matches_key
        && valid_trigger
        && value(principal, "LogonType") == Some("InteractiveToken")
        && value(principal, "RunLevel").unwrap_or("LeastPrivilege") == role.level()
        && value(settings, "Hidden") != Some("true")
        && value(settings, "Enabled") != Some("false")
        && value(settings, "AllowStartOnDemand") != Some("false")
        && value(settings, "ExecutionTimeLimit") == Some("PT0S")
        && value(settings, "MultipleInstancesPolicy").unwrap_or("IgnoreNew") == "IgnoreNew")
}

// Deadline applies only to startup. Individual selections have their own deadline.
pub fn connected_in_time(ready: bool, elapsed: std::time::Duration) -> bool {
    ready || elapsed <= std::time::Duration::from_secs(8)
}
pub fn should_resume(grant: Grant, unlocked: bool, already_busy: bool) -> bool {
    grant == Grant::Installed && unlocked && !already_busy
}

/// Execute a two-task update with a compensation step for every successful write.
/// Only preflighted, application-owned snapshots may enter this transaction.
pub fn register_pair<T>(
    previous: [(Role, Option<T>); 2],
    valid: impl Fn(&T) -> bool,
    write: impl Fn(Role, bool) -> Result<(), &'static str>,
    verify: impl Fn(Role) -> Result<bool, &'static str>,
    restore: impl Fn(Role, Option<T>) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let mut undo = Vec::new();
    let result = (|| {
        for (role, old) in previous {
            if old.as_ref().is_some_and(&valid) {
                continue;
            }
            write(role, old.is_some())?;
            undo.push((role, old));
        }
        for role in [Role::Tray, Role::Reader] {
            if !verify(role)? {
                return Err(PARTIAL);
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let mut restored = true;
        for (role, old) in undo.into_iter().rev() {
            restored &= restore(role, old).is_ok();
        }
        if !restored {
            return Err(PARTIAL);
        }
    }
    result
}

pub fn remove_pair(
    tray: bool,
    reader: bool,
    delete: impl Fn(Role) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if reader {
        delete(Role::Reader)?;
    }
    if tray {
        // If the reader is gone, the client must also end the live session
        // even when removal of the limited login task needs another attempt.
        delete(Role::Tray).map_err(|e| if reader { PARTIAL } else { e })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const SID: &str = "S-1-5-21-1-2-3-1001";
    const DIR: &str = r"C:\Program Files\Seltrans";
    const KEY: &str = "Alt+Shift+T";
    fn inspect(
        xml: &str,
        role: Role,
        sid: &str,
        dir: &str,
        key: &str,
    ) -> Result<bool, &'static str> {
        super::inspect(xml, role, sid, Some(r"PC\Zoë 用户"), dir, key)
    }
    /// What Windows 11 returns after registering `definition`: reordered, defaults
    /// dropped, and the trigger's SID replaced by the account name.
    fn stored(role: Role, trigger_user: &str) -> String {
        let (triggers, level, file, args) = match role {
            Role::Tray => (
                format!(
                    "<Triggers><LogonTrigger><UserId>{trigger_user}</UserId></LogonTrigger></Triggers>"
                ),
                "",
                "seltrans.exe",
                "tray --login",
            ),
            Role::Reader => (
                "<Triggers />".into(),
                "<RunLevel>HighestAvailable</RunLevel>",
                "seltrans-assist.exe",
                "--reader Alt+Shift+T",
            ),
        };
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Source>{SOURCE}</Source><URI>\task</URI></RegistrationInfo>
  <Principals><Principal id="Owner"><UserId>{SID}</UserId><LogonType>InteractiveToken</LogonType>{level}</Principal></Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <IdleSettings><StopOnIdleEnd>true</StopOnIdleEnd></IdleSettings>
  </Settings>
  {triggers}
  <Actions Context="Owner"><Exec><Command>{DIR}\{file}</Command><Arguments>{args}</Arguments><WorkingDirectory>{DIR}</WorkingDirectory></Exec></Actions>
</Task>"#
        )
    }
    #[test]
    fn accept_tasks_as_stored_by_windows() {
        assert_eq!(
            inspect(&stored(Role::Reader, ""), Role::Reader, SID, DIR, KEY),
            Ok(true)
        );
        for user in [SID, r"PC\Zoë 用户", r"pc\zoË 用户"] {
            assert_eq!(
                inspect(&stored(Role::Tray, user), Role::Tray, SID, DIR, KEY),
                Ok(true)
            );
        }
        for user in ["S-1-5-21-1-2-3-1002", r"PC\other", "Zoë 用户", ""] {
            assert_eq!(
                inspect(&stored(Role::Tray, user), Role::Tray, SID, DIR, KEY),
                Ok(false)
            );
        }
        let xml = stored(Role::Tray, r"PC\Zoë 用户");
        assert_eq!(
            super::inspect(&xml, Role::Tray, SID, None, DIR, KEY),
            Ok(false)
        );
    }
    #[test]
    fn cleanup_only_names_our_own_tasks() {
        for role in [Role::Tray, Role::Reader] {
            assert_eq!(task_owner(&role.name(SID)), Some((role, SID)));
        }
        for name in [
            "Seltrans Login",
            "Seltrans Login - ",
            "Seltrans Login - S-1-",
            "Seltrans Login - Administrator",
            "Seltrans Selection Reader - S-1-5-21 copy",
            "My Seltrans Login - S-1-5-21-1",
        ] {
            assert_eq!(task_owner(name), None, "{name}");
        }
    }
    #[test]
    fn interactive_login_starts_only_the_limited_tray() {
        for role in [Role::Reader, Role::Tray] {
            let xml = definition(role, SID, DIR, KEY).unwrap();
            assert!(inspect(&xml, role, SID, DIR, KEY).unwrap());
            assert_eq!(xml.contains("<LogonTrigger>"), role == Role::Tray);
            assert_eq!(xml.contains("HighestAvailable"), role == Role::Reader);
            assert!(!xml.contains("Password") && !xml.contains("SYSTEM") && !xml.contains("$(Arg"));
            assert!(xml.contains("InteractiveToken") && xml.contains("PT0S"));
        }
        assert!(descriptor(SID).contains(&format!("FRFX;;;{SID}")));
        assert!(definition(Role::Reader, SID, DIR, "Alt+T --other").is_err());
    }
    #[test]
    fn reject_foreign_or_modified_tasks() {
        let xml = definition(Role::Reader, SID, DIR, KEY).unwrap();
        for other in [
            xml.replace(SID, "S-1-5-18"),
            xml.replace("seltrans-assist.exe", "other.exe"),
            xml.replace("--reader", "--install"),
            xml.replace("</Actions>", "<Exec/></Actions>"),
        ] {
            assert!(inspect(&other, Role::Reader, SID, DIR, KEY).is_err());
        }
        for bad in [
            xml.replace("PT0S", "PT15M"),
            xml.replace("InteractiveToken", "Password"),
            xml.replace("Hidden>false", "Hidden>true"),
            xml.replace(KEY, "Alt+G"),
        ] {
            assert_eq!(inspect(&bad, Role::Reader, SID, DIR, KEY), Ok(false));
        }
    }
    #[test]
    fn repeated_login_and_partial_registration() {
        assert_eq!(state(false, false, true), Grant::Off);
        assert_eq!(state(false, true, true), Grant::Incomplete);
        assert_eq!(state(true, true, false), Grant::Incomplete);
        assert_eq!(state(true, true, true), Grant::Installed);
    }
}

#[cfg(test)]
mod lifecycle {
    use super::*;
    use std::{cell::RefCell, time::Duration};
    #[test]
    fn login_restart_lock_and_unlimited_runtime() {
        assert!(!should_resume(Grant::Off, true, false));
        assert!(!should_resume(Grant::Incomplete, true, false));
        assert!(!should_resume(Grant::Installed, false, false));
        assert!(!should_resume(Grant::Installed, true, true));
        for _ in 0..2 {
            assert!(should_resume(Grant::Installed, true, false));
            for seconds in [899, 900, 901, 3600, 259201] {
                assert!(connected_in_time(true, Duration::from_secs(seconds)));
            }
        }
        assert!(!connected_in_time(false, Duration::from_secs(9)));
        assert_eq!(
            crate::protocol::decode(b"occupied", 0, None),
            Ok(crate::protocol::Event::Stop(crate::protocol::OCCUPIED))
        );
    }
    #[test]
    fn registration_repair_and_uninstall_simulation() {
        let tasks = RefCell::new(vec![]);
        let apply = |prior| {
            register_pair(
                prior,
                |v: &bool| *v,
                |r, _| {
                    tasks.borrow_mut().push(r);
                    Ok(())
                },
                |r| Ok(tasks.borrow().contains(&r)),
                |_, _| panic!(),
            )
        };
        apply([(Role::Tray, None), (Role::Reader, None)]).unwrap();
        apply([(Role::Tray, Some(true)), (Role::Reader, Some(true))]).unwrap();
        assert_eq!(tasks.borrow().len(), 2);
        tasks.borrow_mut().pop();
        apply([(Role::Tray, Some(true)), (Role::Reader, None)]).unwrap();
        assert_eq!(tasks.borrow().len(), 2);
        remove_pair(true, true, |r| {
            assert_eq!(tasks.borrow_mut().pop(), Some(r));
            Ok(())
        })
        .unwrap();
        remove_pair(false, false, |_| panic!()).unwrap();
        assert!(tasks.borrow().is_empty());
    }
    #[test]
    fn revoke_stops_on_reader_failure_and_reports_partial_cleanup() {
        let removed = RefCell::new(Vec::new());
        assert_eq!(
            remove_pair(true, true, |role| {
                removed.borrow_mut().push(role);
                Err(POLICY)
            }),
            Err(POLICY)
        );
        assert_eq!(*removed.borrow(), vec![Role::Reader]);
        assert_eq!(
            remove_pair(true, true, |role| match role {
                Role::Reader => Ok(()),
                Role::Tray => Err(POLICY),
            }),
            Err(PARTIAL)
        );
        remove_pair(true, false, |role| {
            assert_eq!(role, Role::Tray);
            Ok(())
        })
        .unwrap();
    }
    #[test]
    fn rollback_on_second_write_or_failed_readback() {
        for failure in [true, false] {
            let reverted = RefCell::new(Vec::new());
            let r = register_pair(
                [(Role::Tray, Some(false)), (Role::Reader, None)],
                |s| *s,
                |role, _| {
                    if failure && role == Role::Reader {
                        Err(POLICY)
                    } else {
                        Ok(())
                    }
                },
                |_| Ok(false),
                |role, s| {
                    reverted.borrow_mut().push((role, s));
                    Ok(())
                },
            );
            assert!(r.is_err());
            assert_eq!(reverted.borrow().last(), Some(&(Role::Tray, Some(false))));
            assert_eq!(reverted.borrow().len(), if failure { 1 } else { 2 });
        }
    }
}
