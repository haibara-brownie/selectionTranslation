//! Normal-integrity side. No helper command channel. The only input is one
//! authorized task. Only explicit settings actions may invoke the setup utility.
use crate::{
    access::{Owned, foreground, identity, on_desktop},
    protocol::*,
    trust::*,
};
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, SECURITY_ATTRIBUTES},
    Storage::FileSystem::*,
    System::{Com::*, Pipes::*, SystemInformation::GetTickCount64, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub fn available() -> Result<(), &'static str> {
    if !on_desktop()
        || !crate::access::unlocked()
        || identity(unsafe { GetCurrentProcess() })?.integrity != 0x2000
    {
        return Err("请从普通用户桌面以标准权限运行主程序。");
    }
    installation(APP).map(|_| ())
}

fn server() -> Result<Owned, &'static str> {
    // SAFETY: owner SID, security descriptor and name remain live through CreateNamedPipeW.
    unsafe {
        let own = identity(GetCurrentProcess())?;
        let mut sid = null_mut();
        if ConvertSidToStringSidW(own.sid(), &mut sid) == 0 {
            return Err(REFUSED);
        }
        let _sid = Local(sid.cast());
        let sddl = wide(format!("D:P(A;;GA;;;{})", string(sid)));
        let mut descriptor = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(REFUSED);
        }
        let _sd = Local(descriptor);
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let pipe = CreateNamedPipeW(
            pipe_name()?.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            128,
            MAX_FRAME as u32,
            0,
            &sa,
        );
        if pipe == INVALID_HANDLE_VALUE {
            return Err(REFUSED);
        }
        Ok(Owned(pipe))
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
pub fn normal_process() -> bool {
    identity(unsafe { GetCurrentProcess() }).is_ok_and(|id| id.integrity == 0x2000)
}

pub fn manage(remove: bool, key: &str) -> Result<(), &'static str> {
    use crate::{login::*, scheduler::*};
    available()?;
    let own = identity(unsafe { GetCurrentProcess() })?;
    if own.elevation != windows_sys::Win32::Security::TokenElevationTypeLimited {
        return Err(ACCOUNT);
    }
    let dir = installation(APP)?;
    let key = if remove { "Alt+Shift+T" } else { key };
    validate_key(key)?;
    let exe = wide(dir.join(SETUP));
    let cwd = wide(&dir);
    let action = if remove { "--revoke" } else { "--install" };
    let args = wide(format!("{action} {} {key}", std::process::id()));
    // SAFETY: no shell or command string. A fixed executable and ASCII-only arguments.
    unsafe {
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return Err(START_FAILED);
        }
        let _com = Apartment;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: windows_sys::w!("runas"),
            lpFile: exe.as_ptr(),
            lpDirectory: cwd.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err(launch_failure(GetLastError() == ERROR_CANCELLED));
        }
        let process = Owned(info.hProcess);
        if WaitForSingleObject(process.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(POLICY);
        }
        let mut code = 1;
        if GetExitCodeProcess(process.0, &mut code) == 0 {
            return Err(POLICY);
        }
        match code {
            0 => Ok(()),
            EXIT_CANCEL => Err(CANCELLED),
            EXIT_ACCOUNT => Err(ACCOUNT),
            EXIT_CONFLICT => Err(UNSAFE),
            EXIT_PARTIAL => Err(PARTIAL),
            _ => Err(POLICY),
        }
    }
}

/// Only reconnect to an already authorized, exact task. No UAC on this path.
pub fn session(
    key: &str,
    stop: &AtomicBool,
    mut notify: impl FnMut(Event),
) -> Result<(), &'static str> {
    available()?;
    crate::login::validate_key(key)?;
    let dir = installation(APP)?;
    let pipe = server()?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    crate::scheduler::start(key)?;
    let start = Instant::now();
    let mut retried = false;
    let process = loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(8) {
            return Err(START_FAILED);
        }
        unsafe {
            let ok = ConnectNamedPipe(pipe.0, null_mut());
            let error = GetLastError();
            if ok != 0 || error == ERROR_PIPE_CONNECTED {
                let mut pid = 0;
                if GetNamedPipeClientProcessId(pipe.0, &mut pid) == 0 {
                    return Err(REFUSED);
                }
                let process = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                );
                if process.is_null() {
                    return Err(REFUSED);
                }
                let process = Owned(process);
                validate(&process, pid, &dir.join(HELPER), false)?;
                break process;
            }
            if error != ERROR_PIPE_LISTENING {
                return Err(REFUSED);
            }
        }
        // IgnoreNew may have coalesced a fast restart with the exiting process.
        if !retried && start.elapsed() > Duration::from_secs(2) {
            retried = true;
            crate::scheduler::start(key)?;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let result = receive(&pipe, &process, stop, &mut notify);
    drop(pipe);
    unsafe {
        WaitForSingleObject(process.0, 2200);
    }
    result
}

fn receive(
    pipe: &Owned,
    process: &Owned,
    stop: &AtomicBool,
    notify: &mut impl FnMut(Event),
) -> Result<(), &'static str> {
    let start = Instant::now();
    let mut buffer = vec![0; MAX_FRAME];
    let mut ready = false;
    while !stop.load(Ordering::Acquire) {
        if !crate::login::connected_in_time(ready, start.elapsed()) {
            return Err(START_FAILED);
        }
        unsafe {
            let mut n = 0;
            if ReadFile(
                pipe.0,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut n,
                null_mut(),
            ) != 0
            {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let frame = &buffer[..n as usize];
                let current = if frame.starts_with(b"text ") || frame.starts_with(b"normal ") {
                    foreground().ok().map(|t| (t.pid, t.hwnd))
                } else {
                    None
                };
                let event = decode(frame, GetTickCount64(), current)?;
                match event {
                    Event::Stop(reason) => return Err(reason),
                    Event::Ready if !ready => ready = true,
                    Event::Ready => return Err(REFUSED),
                    _ if !ready || !alive(process) => return Err(REFUSED),
                    _ => {}
                }
                notify(event);
                buffer[..n as usize].fill(0);
            } else if GetLastError() != ERROR_NO_DATA || !alive(process) {
                return Err(DISCONNECTED);
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}
