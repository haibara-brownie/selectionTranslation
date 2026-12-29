//! Both binaries must be installed together in an administrator-owned, fixed directory.
//! No environment variable, current directory, executable search path or IPC path is trusted.
use crate::{
    access::{Owned, identity},
    protocol::{REFUSED, peer},
};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{Com::CoTaskMemFree, Threading::*},
    UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath},
};
pub const INSTALL: &str =
    "请将主程序和助手安装到受保护的 Program Files\\Seltrans 目录，检查文件权限后再试。";
pub const APP: &str = "seltrans.exe";
pub const SETUP: &str = "seltrans-login.exe";
pub const HELPER: &str = "seltrans-assist.exe";

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
pub fn string(ptr: *const u16) -> String {
    // Only called for NUL-terminated values allocated by system APIs.
    unsafe {
        let mut n = 0;
        while *ptr.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, n))
    }
}
pub struct Local(pub HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn privileged(sid: PSID) -> bool {
    unsafe {
        !sid.is_null()
            && (IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0)
    }
}

fn protected(path: &Path) -> bool {
    let path = wide(path);
    let (mut owner, mut acl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    // SAFETY: Windows owns the validated self-relative descriptor. Keep it alive
    // until all embedded SIDs and ACEs have been inspected. Unknown grants fail closed.
    unsafe {
        if GetFileAttributesW(path.as_ptr()) & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut acl,
                null_mut(),
                &mut descriptor,
            ) != 0
        {
            return false;
        }
        let _descriptor = Local(descriptor);
        restricted(owner, acl)
    }
}
pub(crate) fn restricted(owner: PSID, acl: *mut ACL) -> bool {
    unsafe {
        if !privileged(owner) || acl.is_null() || IsValidAcl(acl) == 0 {
            return false;
        }
        let writes = GENERIC_ALL
            | GENERIC_WRITE
            | WRITE_DAC
            | WRITE_OWNER
            | DELETE
            | FILE_WRITE_DATA
            | FILE_APPEND_DATA
            | FILE_WRITE_EA
            | FILE_WRITE_ATTRIBUTES
            | FILE_DELETE_CHILD;
        for i in 0..(*acl).AceCount {
            let mut raw = null_mut();
            if GetAce(acl, i.into(), &mut raw) == 0 {
                return false;
            }
            let header = &*raw.cast::<ACE_HEADER>();
            if header.AceType == 1 {
                continue;
            } // ACCESS_DENIED_ACE_TYPE
            if header.AceType != 0 || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
            {
                return false;
            }
            let ace = &*raw.cast::<ACCESS_ALLOWED_ACE>();
            let sid = std::ptr::addr_of!(ace.SidStart).cast_mut().cast();
            if ace.Mask & writes != 0 && !privileged(sid) {
                return false;
            }
        }
    }
    true
}

pub fn image(process: HANDLE, expected: &Path) -> bool {
    let mut name = [0u16; 32768];
    let mut len = name.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut len) != 0
            && String::from_utf16_lossy(&name[..len as usize])
                .eq_ignore_ascii_case(&expected.to_string_lossy())
    }
}
pub fn installation(exe: &str) -> Result<PathBuf, &'static str> {
    let mut ptr = null_mut();
    let dir = unsafe {
        if SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut ptr) < 0
            || ptr.is_null()
        {
            return Err(INSTALL);
        }
        let path = PathBuf::from(string(ptr)).join("Seltrans");
        CoTaskMemFree(ptr.cast());
        path
    };
    if !protected(&dir)
        || !protected(&dir.join(APP))
        || !protected(&dir.join(HELPER))
        || !protected(&dir.join(SETUP))
        // MSVC links the loader statically. GNU builds ship the adjacent DLL.
        || (cfg!(target_env = "gnu") && !protected(&dir.join("WebView2Loader.dll")))
        || !image(unsafe { GetCurrentProcess() }, &dir.join(exe))
    {
        return Err(INSTALL);
    }
    Ok(dir)
}

pub fn alive(process: &Owned) -> bool {
    unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT }
}
pub fn validate(
    process: &Owned,
    pipe_pid: u32,
    expected: &Path,
    helper_side: bool,
) -> Result<(), &'static str> {
    unsafe {
        peer(GetProcessId(process.0), pipe_pid, alive(process))?;
        if !image(process.0, expected) {
            return Err(REFUSED);
        }
        let own = identity(GetCurrentProcess())?;
        let other = identity(process.0)?;
        let (app, helper) = if helper_side {
            (&other, &own)
        } else {
            (&own, &other)
        };
        if !own.same_user(&other)
            || own.session == 0
            || own.session != other.session
            || app.integrity != 0x2000
            || helper.integrity != 0x3000
            || app.elevation != TokenElevationTypeLimited
            || helper.elevation != TokenElevationTypeFull
        {
            return Err(REFUSED);
        }
    }
    Ok(())
}
pub fn account() -> Result<(String, u32), &'static str> {
    unsafe {
        let own = identity(GetCurrentProcess())?;
        let mut sid = null_mut();
        if own.session == 0 || ConvertSidToStringSidW(own.sid(), &mut sid) == 0 {
            return Err(REFUSED);
        }
        let _sid = Local(sid.cast());
        Ok((string(sid), own.session))
    }
}
pub fn pipe_name() -> Result<Vec<u16>, &'static str> {
    // Discovery only. Authentication uses kernel pipe peer IDs, live process
    // handles, image paths, account, token type and interactive session.
    let (sid, session) = account()?;
    Ok(wide(format!(r"\\.\pipe\Seltrans-v2-{sid}-{session}")))
}
