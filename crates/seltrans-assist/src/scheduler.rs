//! Task Scheduler 2.0, local service, current interactive user only.
//! No credentials, user-supplied paths, parameter substitution or arbitrary task names.
use crate::{
    access::{Owned, identity, unlocked},
    login::*,
    trust::*,
};
use std::ptr::{null, null_mut};
use windows::{
    Win32::System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        TaskScheduler::*,
        Variant::VARIANT,
    },
    core::BSTR,
};
use windows_sys::Win32::{
    Security::{Authorization::*, *},
    System::{
        Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
        Threading::*,
    },
    UI::WindowsAndMessaging::*,
};

type R<T> = Result<T, &'static str>;
struct Com(bool);
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}
struct Scheduler {
    root: ITaskFolder,
    sid: String,
    account: Option<String>,
    session: u32,
    dir: String,
    _com: Com,
}
struct Snapshot {
    xml: String,
    valid: bool,
    task: IRegisteredTask,
}

fn secure(sddl: &str) -> bool {
    unsafe {
        let mut sd = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return false;
        }
        let _local = Local(sd);
        let (mut owner, mut acl, mut present, mut defaulted) = (null_mut(), null_mut(), 0, 0);
        GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted) != 0
            && GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted) != 0
            && present != 0
            && restricted(owner, acl)
    }
}

/// DOMAIN\user of this process, looked up from the SID just as Task Scheduler does.
/// Works for local, domain and Microsoft accounts. Without a name only the SID matches.
fn account_name() -> Option<String> {
    let own = identity(unsafe { GetCurrentProcess() }).ok()?;
    // SAFETY: the SID is borrowed from a live token buffer.
    unsafe { name_of(own.sid()) }
}
/// # Safety
/// `sid` must point to a valid SID.
unsafe fn name_of(sid: PSID) -> Option<String> {
    // SAFETY: outputs are bounded by the lengths passed in.
    unsafe {
        let (mut name, mut domain) = ([0u16; 512], [0u16; 512]);
        let (mut n, mut d, mut kind) = (name.len() as u32, domain.len() as u32, 0);
        (LookupAccountSidW(
            null(),
            sid,
            name.as_mut_ptr(),
            &mut n,
            domain.as_mut_ptr(),
            &mut d,
            &mut kind,
        ) != 0)
            .then(|| format!("{}\\{}", string(domain.as_ptr()), string(name.as_ptr())))
    }
}

impl Scheduler {
    fn new(exe: &str) -> R<Self> {
        let (sid, session) = account()?;
        Self::open(exe, sid, account_name(), session)
    }
    fn open(exe: &str, sid: String, account: Option<String>, session: u32) -> R<Self> {
        let dir = installation(exe)?.to_str().ok_or(INSTALL)?.to_owned();
        unsafe {
            let hr = CoInitializeEx(null(), COINIT_MULTITHREADED as u32);
            // RPC_E_CHANGED_MODE means the caller already owns an STA.
            if hr < 0 && hr as u32 != 0x80010106 {
                return Err(POLICY);
            }
            let com = Com(hr >= 0);
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).map_err(|_| POLICY)?;
            let v = VARIANT::default();
            service.Connect(&v, &v, &v, &v).map_err(|_| POLICY)?;
            let root = service.GetFolder(&BSTR::from("\\")).map_err(|_| POLICY)?;
            Ok(Self {
                root,
                account,
                sid,
                session,
                dir,
                _com: com,
            })
        }
    }
    fn read(&self, role: Role, key: &str) -> R<Option<Snapshot>> {
        unsafe {
            let name = role.name(&self.sid);
            let task = match self.root.GetTask(&BSTR::from(name.as_str())) {
                Ok(task) => task,
                Err(e) if e.code().0 as u32 == 0x80070002 => return Ok(None),
                Err(_) => return Err(POLICY),
            };
            let sd = task
                .GetSecurityDescriptor(
                    (OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION) as i32,
                )
                .map_err(|_| UNSAFE)?;
            if !secure(&sd.to_string()) {
                return Err(UNSAFE);
            }
            let xml = task.Xml().map_err(|_| POLICY)?.to_string();
            let valid = inspect(
                &xml,
                role,
                &self.sid,
                self.account.as_deref(),
                &self.dir,
                key,
            )? && task.Enabled().map_err(|_| POLICY)?.0 != 0;
            Ok(Some(Snapshot { task, xml, valid }))
        }
    }
    fn pair(&self, key: &str) -> R<Grant> {
        let t = self.read(Role::Tray, key)?;
        let r = self.read(Role::Reader, key)?;
        Ok(state(
            t.is_some(),
            r.is_some(),
            t.iter().chain(r.iter()).all(|s| s.valid),
        ))
    }
    fn write(&self, role: Role, xml: &str, update: bool) -> R<()> {
        let flags = if update { TASK_UPDATE.0 } else { TASK_CREATE.0 };
        unsafe {
            self.root
                .RegisterTask(
                    &BSTR::from(role.name(&self.sid).as_str()),
                    &BSTR::from(xml),
                    flags | TASK_DONT_ADD_PRINCIPAL_ACE.0 | TASK_IGNORE_REGISTRATION_TRIGGERS.0,
                    &VARIANT::from(self.sid.as_str()),
                    &VARIANT::default(),
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &VARIANT::from(descriptor(&self.sid).as_str()),
                )
                .map_err(|_| POLICY)?;
        }
        Ok(())
    }
    fn delete(&self, role: Role) -> R<()> {
        unsafe {
            self.root
                .DeleteTask(&BSTR::from(role.name(&self.sid).as_str()), 0)
                .map_err(|_| POLICY)
        }
    }
    fn change(&self, key: &str, remove: bool) -> R<()> {
        // Preflight both definitions before a write, including the second task.
        let reader = self.read(Role::Reader, key)?;
        let tray = self.read(Role::Tray, key)?;
        if remove {
            // Remove the privileged action first. A leftover limited login can be retried.
            remove_pair(tray.is_some(), reader.is_some(), |role| self.delete(role))?;
            return if self.pair(key) == Ok(Grant::Off) {
                Ok(())
            } else {
                Err(PARTIAL)
            };
        }
        validate_key(key)?;
        register_pair(
            [(Role::Tray, tray), (Role::Reader, reader)],
            |old| old.valid,
            |role, update| self.write(role, &definition(role, &self.sid, &self.dir, key)?, update),
            |role| Ok(self.read(role, key)?.is_some_and(|v| v.valid)),
            |role, old| match old {
                Some(snapshot) => self.write(role, &snapshot.xml, true),
                None => self.delete(role),
            },
        )
    }
}

pub fn status(key: &str) -> R<Grant> {
    Scheduler::new(APP)?.pair(key)
}
pub(crate) fn authorized_reader(key: &str) -> bool {
    Scheduler::new(HELPER).and_then(|s| s.pair(key)) == Ok(Grant::Installed)
}
pub(crate) fn start(key: &str) -> R<()> {
    let s = Scheduler::new(APP)?;
    if s.pair(key)? != Grant::Installed {
        return Err(PARTIAL);
    }
    let task = s
        .read(Role::Reader, key)?
        .filter(|t| t.valid)
        .ok_or(PARTIAL)?
        .task;
    // No arguments are provided to RunEx. The task contains only the fixed
    // installed reader and the validated registration-time shortcut.
    unsafe {
        task.RunEx(
            &VARIANT::default(),
            TASK_RUN_USE_SESSION_ID.0,
            s.session as i32,
            &BSTR::new(),
        )
        .map_err(|_| POLICY)?;
    }
    Ok(())
}

/// Uninstaller only: remove the tasks of every account that point to this installation.
/// They would otherwise start missing files. Foreign or altered tasks are left alone.
fn purge() -> R<()> {
    // Also valid in session 0, where management tools run silent uninstalls.
    let mut s = Scheduler::open(SETUP, String::new(), None, 0)?;
    let mut names = Vec::new();
    unsafe {
        let tasks = s.root.GetTasks(TASK_ENUM_HIDDEN.0).map_err(|_| POLICY)?;
        for i in 1..=tasks.Count().map_err(|_| POLICY)? {
            let task = tasks.get_Item(&VARIANT::from(i)).map_err(|_| POLICY)?;
            names.push(task.Name().map_err(|_| POLICY)?.to_string());
        }
    }
    let mut result = Ok(());
    for (role, sid) in names.iter().filter_map(|name| task_owner(name)) {
        s.sid = sid.to_owned();
        s.account = unsafe {
            let mut raw = null_mut();
            (ConvertStringSidToSidW(wide(sid).as_ptr(), &mut raw) != 0)
                .then(|| Local(raw))
                .and_then(|sid| name_of(sid.0))
        };
        // The recorded shortcut does not matter here, only who the task belongs to.
        match s.read(role, "Alt+Shift+T") {
            Ok(Some(_)) => result = result.and(s.delete(role)),
            Ok(None) => {}
            Err(e) => result = result.and(Err(e)),
        }
    }
    result
}

pub const EXIT_CANCEL: u32 = 2;
pub const EXIT_ACCOUNT: u32 = 3;
pub const EXIT_CONFLICT: u32 = 4;
pub const EXIT_PARTIAL: u32 = 5;
pub fn setup() -> R<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let own = identity(unsafe { GetCurrentProcess() })?;
    // No prompt: started by the uninstaller, which is already elevated and confirmed.
    if args == ["--purge"] {
        return if own.integrity >= 0x3000 {
            purge()
        } else {
            Err(ACCOUNT)
        };
    }
    if own.integrity != 0x3000 || own.elevation != TokenElevationTypeFull || !unlocked() {
        return Err(ACCOUNT);
    }
    let dir = installation(SETUP)?;
    let (remove, key, parent) = match args.as_slice() {
        [action] if action == "--uninstall-login" => (true, "Alt+Shift+T", None),
        [action, pid, key] if action == "--install" || action == "--revoke" => {
            let pid = pid.parse::<u32>().map_err(|_| ACCOUNT)?;
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                )
            };
            if handle.is_null() {
                return Err(ACCOUNT);
            }
            let app = Owned(handle);
            validate(&app, pid, &dir.join(APP), true).map_err(|_| ACCOUNT)?;
            validate_key(key)?;
            (action == "--revoke", key.as_str(), Some(app))
        }
        _ => return Err(UNSAFE),
    };
    let s = Scheduler::new(SETUP)?;
    let details = if remove {
        "将卸载当前账户的管理员窗口取词助手。其他启动项和个人配置不变。".to_owned()
    } else {
        format!(
            "将为当前账户安装管理员窗口取词助手，并让划词翻译随登录启动。\n\n仅在按下 {key} 后读取当前选区，交给主程序翻译。退出应用后停止，可随时在设置里卸载。"
        )
    };
    let answer = unsafe {
        MessageBoxW(
            null_mut(),
            wide(format!("{details}\n\n{}\n{}\n\n确认继续？", s.sid, s.dir)).as_ptr(),
            windows_sys::w!("划词翻译 · 管理员窗口取词助手"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND,
        )
    };
    if answer != IDYES {
        return Err(crate::protocol::CANCELLED);
    }
    if !unlocked() || parent.as_ref().is_some_and(|p| !alive(p)) {
        return Err(ACCOUNT);
    }
    s.change(key, remove)
}
