//! Both binaries must be installed together in an administrator-owned, fixed directory.
//! No environment variable, current directory, executable search path or IPC path is trusted.
use crate::{
    access::{Owned, identity},
    login::MISSING,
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
pub const INSTALL: &str = "助手只能在默认安装位置使用。请用安装包重装到 Program Files\\seltrans。";
/// NT SERVICE\TrustedInstaller, the same on every Windows installation.
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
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
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || trusted_installer(sid))
    }
}
/// Windows gives this service full control over everything below Program Files.
unsafe fn trusted_installer(sid: PSID) -> bool {
    unsafe {
        let mut known = null_mut();
        if ConvertStringSidToSidW(wide(TRUSTED_INSTALLER).as_ptr(), &mut known) == 0 {
            return false;
        }
        let known = Local(known);
        EqualSid(sid, known.0) != 0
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
            // Denials grant nothing. Inherit-only entries, such as CREATOR OWNER below
            // Program Files, do not apply to this object. Every used file is checked itself.
            if header.AceType == 1 || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
                continue;
            }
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
    // Copied or custom builds may come without the reader.
    if !dir.join(HELPER).is_file() || !dir.join(SETUP).is_file() {
        return Err(MISSING);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    fn accepts(sddl: &str) -> bool {
        let (mut sd, mut owner, mut acl) = (null_mut(), null_mut(), null_mut());
        let (mut present, mut defaulted) = (0, 0);
        unsafe {
            assert_ne!(
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    wide(sddl).as_ptr(),
                    SDDL_REVISION_1,
                    &mut sd,
                    null_mut(),
                ),
                0
            );
            let _sd = Local(sd);
            GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted);
            GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted);
            restricted(owner, acl)
        }
    }
    #[test]
    fn accept_program_files_defaults_only() {
        let ti = TRUSTED_INSTALLER;
        let inherited = format!(
            "D:AI(A;ID;FA;;;{ti})(A;CIIOID;GA;;;{ti})(A;ID;FA;;;SY)(A;OICIIOID;GA;;;SY)\
             (A;ID;FA;;;BA)(A;OICIIOID;GA;;;BA)(A;ID;0x1200a9;;;BU)(A;OICIIOID;GXGR;;;BU)\
             (A;OICIIOID;GA;;;CO)(A;ID;0x1200a9;;;AC)"
        );
        assert!(accepts(&format!("O:BA{inherited}")));
        assert!(accepts(&format!("O:{ti}{inherited}")));
        assert!(accepts("O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;BU)"));
        // Owned or writable by a normal account.
        assert!(!accepts(&format!("O:BU{inherited}")));
        assert!(!accepts(&format!("O:BA{inherited}(A;;FA;;;BU)")));
        assert!(!accepts(&format!("O:BA{inherited}(A;OICI;0x1301bf;;;AU)")));
        assert!(!accepts("O:BAD:(A;;FA;;;S-1-5-80-1-2-3-4-5)"));
    }
}
