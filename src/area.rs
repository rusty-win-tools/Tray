use crate::library::{Desk, Library};
use pulse_ui::{eframe, egui, native};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    ptr::null,
    rc::{Rc, Weak},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 115;
const SUBCLASS: usize = 0x54524159;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

pub enum Choice {
    Search,
    Switch(Desk),
    Show(PathBuf),
    Exit,
}

pub struct Area {
    hwnd: HWND,
    ctx: egui::Context,
    taskbar_created: u32,
    attached: Cell<bool>,
    active: Cell<bool>,
    library: RefCell<Library>,
    choices: RefCell<Vec<Choice>>,
}

// The subclass belongs only to our own UI thread. Keep no pointers to application
// storage in Windows: nested menu messages can outlive a particular egui frame.
thread_local! {
    static OWNER: RefCell<Weak<Area>> = const { RefCell::new(Weak::new()) };
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _: usize,
    _: usize,
) -> isize {
    let area = OWNER.with(|slot| slot.borrow().upgrade());
    if let Some(area) = area.filter(|a| a.hwnd == hwnd) {
        if msg == CALLBACK {
            match lp as u32 & 0xffff {
                NIN_SELECT | KEY_SELECT => area.choose(Choice::Search),
                WM_CONTEXTMENU => area.popup(wp),
                _ => {}
            }
            return 0;
        }
        if msg == area.taskbar_created && msg != 0 {
            area.active.set(false);
            area.install();
        } else if msg == WM_NCDESTROY {
            area.detach();
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

impl Area {
    pub fn new(cc: &eframe::CreationContext<'_>, library: &Library) -> Rc<Self> {
        let area = Rc::new(Self {
            hwnd: native::window(cc) as HWND,
            ctx: cc.egui_ctx.clone(),
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            attached: Cell::new(false),
            active: Cell::new(false),
            library: RefCell::new(library.clone()),
            choices: RefCell::new(Vec::new()),
        });
        OWNER.with(|slot| slot.replace(Rc::downgrade(&area)));
        area.install();
        area
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn with_tip(&self) -> NOTIFYICONDATAW {
        let mut data = self.data();
        let library = self.library.borrow();
        let count = library.visible(false, "").count();
        let tip = format!(
            "Tray · {} · {count} saved\nClick to search · Right-click for tools",
            library.active.name()
        );
        data.uFlags = NIF_TIP | NIF_SHOWTIP;
        for (slot, ch) in data.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *slot = ch;
        }
        data
    }

    pub fn install(&self) {
        if self.active.get() || self.hwnd.is_null() {
            return;
        }
        unsafe {
            if !self.attached.get() {
                if SetWindowSubclass(self.hwnd, Some(callback), SUBCLASS, 0) == 0 {
                    return;
                }
                self.attached.set(true);
            }
            let mut data = self.with_tip();
            data.uFlags |= NIF_MESSAGE | NIF_ICON;
            data.uCallbackMessage = CALLBACK;
            data.hIcon = LoadImageW(
                GetModuleHandleW(null()),
                1usize as _,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            );
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            if !data.hIcon.is_null() && Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                if Shell_NotifyIconW(NIM_SETVERSION, &data) != 0 {
                    self.active.set(true);
                } else {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                }
            }
        }
        if !self.active.get() {
            self.restore();
        }
    }

    pub fn sync(&self, library: &Library) {
        self.library.replace(library.clone());
        if self.active.get() && unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.with_tip()) } == 0 {
            self.active.set(false);
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
            self.install();
        }
    }

    pub fn available(&self) -> bool {
        self.active.get()
    }

    pub fn hide(&self) {
        if self.available() {
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn restore(&self) {
        // A hidden winit window need not process a redraw until it is shown.
        unsafe {
            ShowWindow(
                self.hwnd,
                if IsIconic(self.hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(self.hwnd);
        }
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.ctx.request_repaint();
    }

    fn choose(&self, choice: Choice) {
        self.choices.borrow_mut().push(choice);
        self.restore();
    }

    pub fn take(&self) -> Vec<Choice> {
        self.choices.take()
    }

    fn popup(&self, coords: usize) {
        let library = self.library.borrow().clone();
        let mut choices = Vec::new();
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                self.choose(Choice::Search);
                return;
            }
            let mut add = |title: &str, flags: u32, choice: Choice| {
                let label = title
                    .replace('&', "&&")
                    .encode_utf16()
                    .chain([0])
                    .collect::<Vec<_>>();
                choices.push(choice);
                AppendMenuW(menu, MF_STRING | flags, choices.len(), label.as_ptr());
            };
            add("Search Tray…", 0, Choice::Search);
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            for desk in Desk::ALL {
                let flag = if desk == library.active {
                    MF_CHECKED
                } else {
                    0
                };
                add(desk.name(), flag, Choice::Switch(desk));
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            if library.visible(false, "").next().is_none() {
                add("No tools in this context", MF_GRAYED, Choice::Search);
            }
            for tool in library.visible(false, "") {
                add(
                    &format!("Show {}…", tool.name),
                    0,
                    Choice::Show(tool.path.clone()),
                );
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            add("Exit Tray", 0, Choice::Exit);
            let mut point = POINT {
                x: coords as i16 as i32,
                y: (coords >> 16) as i16 as i32,
            };
            if point.x == -1 && point.y == -1 {
                GetCursorPos(&mut point);
            }
            SetForegroundWindow(self.hwnd);
            let id = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.hwnd,
                null(),
            );
            DestroyMenu(menu);
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            if id > 0 && id as usize <= choices.len() {
                self.choose(choices.swap_remove(id as usize - 1));
            } else {
                Shell_NotifyIconW(NIM_SETFOCUS, &self.data());
            }
        }
    }

    fn detach(&self) {
        unsafe {
            if self.active.replace(false) {
                Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
            if self.attached.replace(false) {
                RemoveWindowSubclass(self.hwnd, Some(callback), SUBCLASS);
            }
        }
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        self.detach();
    }
}
