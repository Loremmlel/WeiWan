//! Real Winit benchmarks need a window. Run the whole child process on a
//! separate Win32 desktop so it never shares the user's input or focus.
use std::{env, io, mem::size_of, os::windows::ffi::OsStrExt, ptr, slice};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Environment::GetCommandLineW,
        StationsAndDesktops::*,
        Threading::*,
    },
};

const PREFIX: &str = "Weiwan-Gallery-";

pub fn launch_if_needed() -> io::Result<Option<i32>> {
    if !env::args_os().any(|arg| arg == "--benchmark" || arg == "--measure-idle") {
        return Ok(None);
    }
    if current_desktop()?.starts_with(PREFIX) {
        return Ok(None);
    }
    if env::args_os().any(|arg| arg == "--isolated-desktop-child") {
        return Err(io::Error::other(
            "Windows did not assign the private benchmark desktop",
        ));
    }
    let name = format!("{PREFIX}{}", std::process::id());
    let mut name: Vec<_> = name.encode_utf16().chain([0]).collect();
    let exe: Vec<_> = env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    // Desktop handle stays alive until the child finishes. We never switch
    // the input desktop. Fail before initializing Slint if isolation fails.
    unsafe {
        let desk = CreateDesktopW(
            name.as_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
            ptr::null(),
        );
        if desk.is_null() {
            return Err(io::Error::last_os_error());
        }
        let args = GetCommandLineW();
        let mut len = 0;
        while *args.add(len) != 0 {
            len += 1;
        }
        let mut command_line = slice::from_raw_parts(args, len).to_vec();
        command_line.extend(" --isolated-desktop-child".encode_utf16().chain([0]));
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: name.as_mut_ptr(),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: GetStdHandle(STD_INPUT_HANDLE),
            hStdOutput: GetStdHandle(STD_OUTPUT_HANDLE),
            hStdError: GetStdHandle(STD_ERROR_HANDLE),
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let started = CreateProcessW(
            exe.as_ptr(),
            command_line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            CREATE_NO_WINDOW,
            ptr::null(),
            ptr::null(),
            &startup,
            &mut process,
        );
        if started == 0 {
            let err = io::Error::last_os_error();
            CloseDesktop(desk);
            return Err(err);
        }
        CloseHandle(process.hThread);
        let mut code = 1;
        let result = if WaitForSingleObject(process.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(process.hProcess, &mut code) != 0
        {
            Ok(Some(code as i32))
        } else {
            Err(io::Error::last_os_error())
        };
        CloseHandle(process.hProcess);
        CloseDesktop(desk);
        result
    }
}

fn current_desktop() -> io::Result<String> {
    let mut name = [0u16; 256];
    let mut bytes = 0;
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        if GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut bytes,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(String::from_utf16_lossy(
        &name[..(bytes as usize / 2).saturating_sub(1)],
    ))
}
