pub mod library {
    use crate as pulse_ui;
    include!(r"..\..\..\src\library.rs");
}

pub mod utilities {
    use crate as pulse_ui;
    include!(r"..\..\..\src\utilities.rs");
}

fn save(path: &std::path::Path, data: Vec<u8>) -> std::io::Result<()> {
    use std::{fs, io::Write};
    let pending = path.with_added_extension(format!("{}.pending", std::process::id()));
    let mut file = fs::File::create_new(&pending)?;
    let result = (|| {
        file.write_all(&data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&pending, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

mod native {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync},
    };

    pub fn executable(pid: u32) -> Option<PathBuf> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut path = [0u16; 1024];
            let mut length = path.len() as u32;
            let result = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length);
            CloseHandle(handle);
            (result != 0).then(|| OsString::from_wide(&path[..length as usize]).into())
        }
    }

    pub fn activate(hwnd: isize) -> bool {
        let hwnd = hwnd as *mut _;
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindowAsync(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd) != 0
        }
    }
}
