use crate::library::{Desk, Tool, check_path, key};
use pulse_ui::native;
use std::{
    collections::{HashMap, hash_map::Entry},
    env, io,
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    Storage::FileSystem::GetDriveTypeW,
    System::{
        Diagnostics::ToolHelp::*,
        SystemInformation::GetSystemDirectoryW,
        WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    },
    UI::WindowsAndMessaging::*,
};

fn suggestion(exe: &str) -> Option<(&'static str, [bool; 3])> {
    // Context suggestions only; a file name never establishes trust or a launch target.
    let work = [true, false, false];
    let game = [false, true, false];
    let present = [false, false, true];
    let share = [true, false, true];
    let all = [true; 3];
    Some(match exe.to_ascii_lowercase().as_str() {
        "onedrive.exe" => ("OneDrive", work),
        "dropbox.exe" => ("Dropbox", work),
        "everything.exe" => ("Everything", work),
        "powertoys.exe" => ("PowerToys", work),
        "sharex.exe" => ("ShareX", share),
        "greenshot.exe" => ("Greenshot", share),
        "snippingtool.exe" => ("Snipping Tool", share),
        "teams.exe" | "ms-teams.exe" => ("Teams", share),
        "zoom.exe" => ("Zoom", share),
        "slack.exe" => ("Slack", work),
        "steam.exe" => ("Steam", game),
        "discord.exe" => ("Discord", game),
        "epicgameslauncher.exe" => ("Epic Games Launcher", game),
        "hwinfo64.exe" => ("HWiNFO", game),
        "msiafterburner.exe" => ("Afterburner", game),
        "obs64.exe" => ("OBS Studio", [false, true, true]),
        "vlc.exe" => ("VLC", present),
        "zoomit.exe" | "zoomit64.exe" => ("ZoomIt", present),
        "magnify.exe" => ("Magnifier", present),
        "displayswitch.exe" => ("Project display", present),
        "taskmgr.exe" => ("Task Manager", [true, true, false]),
        "sndvol.exe" => ("Volume Mixer", all),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Visible,
    Background,
    Installed,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Visible => "Window",
            Self::Background => "Process",
            Self::Installed => "Installed",
        }
    }
}

pub struct Candidate {
    pub tool: Tool,
    pub source: Source,
    pub known: bool,
}

#[derive(Default)]
pub struct Scan {
    pub found: Vec<Candidate>,
    pub warnings: Vec<String>,
}

fn candidates(paths: Vec<(PathBuf, Source)>, desk: Desk) -> Vec<Candidate> {
    let mut results: HashMap<String, Candidate> = HashMap::new();
    for (path, source) in paths {
        if check_path(&path).is_err() {
            continue;
        }
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let known = suggestion(&file);
        if (source != Source::Visible && known.is_none())
            || file.eq_ignore_ascii_case("explorer.exe")
        {
            continue;
        }
        match results.entry(key(&path)) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().source = source.min(entry.get().source);
            }
            Entry::Vacant(entry) => {
                let mut tool = Tool::new(path, desk);
                if let Some((name, desks)) = known {
                    tool.name = name.to_owned();
                    tool.desks = desks;
                }
                entry.insert(Candidate {
                    tool,
                    source,
                    known: known.is_some(),
                });
            }
        }
    }
    let mut found = results.into_values().collect::<Vec<_>>();
    found.sort_by_cached_key(|item| {
        (
            !item.known,
            item.tool.name.to_lowercase(),
            key(&item.tool.path),
        )
    });
    found
}

fn local_drive(path: &Path) -> bool {
    let Some(root) = path.to_str().and_then(|text| text.get(..3)) else {
        return false;
    };
    let root = root.encode_utf16().chain([0]).collect::<Vec<_>>();
    matches!(
        unsafe { GetDriveTypeW(root.as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE
    )
}

pub fn verify_file(path: &Path) -> Result<(), String> {
    check_path(path)?;
    if !local_drive(path) {
        return Err("Choose a file on a connected local drive.".into());
    }
    if !path.is_file() {
        return Err(
            "This file is unavailable. Connect the drive or choose another executable under Edit."
                .into(),
        );
    }
    Ok(())
}

struct Window {
    hwnd: HWND,
    pid: u32,
    path: PathBuf,
}

fn visible_pid(hwnd: HWND) -> Option<u32> {
    unsafe {
        if IsWindowVisible(hwnd) == 0
            || hwnd == GetShellWindow()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (cloaked == 0 && pid != 0 && pid != std::process::id()).then_some(pid)
    }
}

fn windows() -> Result<Vec<Window>, String> {
    unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
        // EnumWindows is synchronous; `data` borrows our vector just for this call.
        unsafe { &mut *(data as *mut Vec<HWND>) }.push(hwnd);
        1
    }
    let mut handles: Vec<HWND> = Vec::new();
    if unsafe { EnumWindows(Some(collect), (&raw mut handles) as isize) } == 0 {
        return Err(format!(
            "Cannot list windows: {}",
            io::Error::last_os_error()
        ));
    }
    let mut processes = HashMap::new();
    Ok(handles
        .into_iter()
        .filter_map(|hwnd| {
            let pid = visible_pid(hwnd)?;
            let path = processes
                .entry(pid)
                .or_insert_with(|| native::executable(pid))
                .clone()?;
            Some(Window { hwnd, pid, path })
        })
        .collect())
}

fn known_processes(paths: &mut Vec<(PathBuf, Source)>) -> io::Result<()> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut item = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut item);
        while more != 0 {
            let n = item
                .szExeFile
                .iter()
                .position(|&x| x == 0)
                .unwrap_or(item.szExeFile.len());
            if suggestion(&String::from_utf16_lossy(&item.szExeFile[..n])).is_some()
                && let Some(path) = native::executable(item.th32ProcessID)
            {
                paths.push((path, Source::Background));
            }
            more = Process32NextW(snapshot, &mut item);
        }
        CloseHandle(snapshot);
    }
    Ok(())
}

fn installed(paths: &mut Vec<(PathBuf, Source)>) {
    let mut probe = |path: PathBuf| {
        if verify_file(&path).is_ok() {
            paths.push((path, Source::Installed));
        }
    };
    let mut system = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if n > 0 && n < system.len() {
        let dir = PathBuf::from(String::from_utf16_lossy(&system[..n]));
        for exe in [
            "taskmgr.exe",
            "SnippingTool.exe",
            "SndVol.exe",
            "Magnify.exe",
            "DisplaySwitch.exe",
        ] {
            probe(dir.join(exe));
        }
    }
    for (base, relative) in [
        ("LOCALAPPDATA", r"Microsoft\OneDrive\OneDrive.exe"),
        ("APPDATA", r"Zoom\bin\Zoom.exe"),
        ("ProgramFiles", r"Microsoft OneDrive\OneDrive.exe"),
        ("ProgramFiles", r"Everything\Everything.exe"),
        ("ProgramFiles", r"PowerToys\PowerToys.exe"),
        ("ProgramFiles", r"VideoLAN\VLC\vlc.exe"),
        ("ProgramFiles", r"obs-studio\bin\64bit\obs64.exe"),
        ("ProgramFiles(x86)", r"Steam\Steam.exe"),
    ] {
        if let Some(dir) = env::var_os(base) {
            probe(PathBuf::from(dir).join(relative));
        }
    }
}

fn discover(desk: Desk) -> Scan {
    let mut scan = Scan::default();
    let mut paths = Vec::new();
    match windows() {
        Ok(windows) => paths.extend(windows.into_iter().map(|w| (w.path, Source::Visible))),
        Err(e) => scan.warnings.push(e),
    }
    if let Err(e) = known_processes(&mut paths) {
        scan.warnings
            .push(format!("Background tools unavailable: {e}"));
    }
    installed(&mut paths);
    scan.found = candidates(paths, desk);
    scan
}

pub enum Request {
    Scan(Desk),
    Show(Tool),
    Launch(Tool),
}

pub enum Outcome {
    Scanned(Scan),
    OfferLaunch(Tool),
    Done(String),
}

fn show_window(
    tool: &Tool,
    windows: Vec<Window>,
    current_owner: impl Fn(HWND) -> Option<u32>,
    activate: impl Fn(HWND) -> bool,
) -> Result<bool, String> {
    let target = key(&tool.path);
    for window in windows {
        if key(&window.path) != target || current_owner(window.hwnd) != Some(window.pid) {
            continue;
        }
        if activate(window.hwnd) {
            return Ok(true);
        }
        return Err(
            "Windows declined the focus change. Select the existing window on your taskbar.".into(),
        );
    }
    Ok(false)
}

impl Request {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Scan(_) => "Finding utilities…",
            Self::Show(_) => "Looking for a window…",
            Self::Launch(_) => "Starting utility…",
        }
    }

    pub fn run(self) -> Result<Outcome, String> {
        match self {
            Self::Scan(desk) => Ok(Outcome::Scanned(discover(desk))),
            Self::Show(tool) => {
                if show_window(&tool, windows()?, visible_pid, |hwnd| {
                    native::activate(hwnd as isize)
                })? {
                    return Ok(Outcome::Done(format!("Switched to {}.", tool.name)));
                }
                verify_file(&tool.path)?;
                Ok(Outcome::OfferLaunch(tool))
            }
            Self::Launch(tool) => {
                verify_file(&tool.path)?;
                let mut command = Command::new(&tool.path);
                if let Some(dir) = tool.path.parent() {
                    command.current_dir(dir);
                }
                command
                    .spawn()
                    .map_err(|e| format!("Cannot start {}: {e}", tool.name))?;
                Ok(Outcome::Done(format!("Started {}.", tool.name)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_requires_the_saved_path_and_a_still_matching_owner() {
        let tool = Tool::new(r"C:\Tools\Board.exe".into(), Desk::Work);
        let window = |path: &str| Window {
            hwnd: std::ptr::null_mut(),
            pid: 82,
            path: path.into(),
        };
        let not_matched = vec![
            Window {
                pid: 99,
                ..window(r"D:\Other\Board.exe")
            },
            window(r"C:\Tools\Board.exe"),
        ];
        let found =
            show_window(&tool, not_matched, |_| Some(99), |_| panic!("stale window")).unwrap();
        assert!(!found);
        let matching = || vec![window(r"c:\TOOLS\Board.EXE")];
        assert!(show_window(&tool, matching(), |_| Some(82), |_| true).unwrap());
        assert!(show_window(&tool, matching(), |_| Some(82), |_| false).is_err());
    }

    #[test]
    fn discovery_merges_only_exact_paths_and_prefers_window_evidence() {
        let list = candidates(
            vec![
                (r"D:\One\Discord.exe".into(), Source::Installed),
                (r"d:\ONE\Discord.EXE".into(), Source::Visible),
                (r"D:\Two\Discord.exe".into(), Source::Background),
                (r"D:\private.exe".into(), Source::Background),
                (r"D:\My Utility.exe".into(), Source::Visible),
            ],
            Desk::Work,
        );
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].source, Source::Visible);
        assert_eq!(list[1].source, Source::Background);
        assert!(list[0].tool.contains(Desk::Gaming));
        assert_eq!(list[2].tool.name, "My Utility");
        assert!(list[2].tool.contains(Desk::Work));
    }

    #[test]
    fn context_suggestions_can_span_multiple_desks() {
        let list = candidates(
            vec![(r"C:\Studio\obs64.exe".into(), Source::Background)],
            Desk::Work,
        );
        let tool = &list[0].tool;
        assert!(tool.contains(Desk::Presentation));
        assert!(tool.contains(Desk::Gaming));
        assert!(!tool.contains(Desk::Work));
    }
}
