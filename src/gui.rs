//! Shared Win32 window and notification-area event loop. All HWNDs stay on the UI thread.
use anyhow::{ensure, Result};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::EnableWindow, Shell::*,
        WindowsAndMessaging::*,
    },
};

pub const STOP: usize = 100;
pub const TICK: usize = 101;
const SHOW: usize = 102;
const HIDE: usize = 103;
const EXIT: usize = 104;
const MENU: usize = 105;
const REFRESH: usize = 106;
const TRAY: u32 = WM_APP + 1;
const EVENT: u32 = WM_APP + 2;
static RESTART: AtomicU32 = AtomicU32::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn error(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Windows Remote MCP").as_ptr(),
            MB_ICONERROR,
        );
    }
}

// Forward actions to the outer pump to avoid mutable state in a reentrant window procedure.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let command = match msg {
        WM_COMMAND if w >> 16 == 0 => w & 65535,
        WM_CLOSE => HIDE,
        WM_SYSCOMMAND if w & 0xfff0 == SC_MINIMIZE as usize => HIDE,
        TRAY if l as u32 == WM_RBUTTONUP => MENU,
        TRAY if l as u32 == WM_LBUTTONDBLCLK => SHOW,
        _ if msg != 0 && msg == RESTART.load(Ordering::Relaxed) => REFRESH,
        _ => return DefWindowProcW(hwnd, msg, w, l),
    };
    PostMessageW(hwnd, EVENT, command, 0);
    0
}

pub struct Window {
    hwnd: HWND,
    banner: HWND,
    font: HFONT,
    heading: HFONT,
    dpi: i32,
    icon: NOTIFYICONDATAW,
    installed: bool,
    sharing: bool,
    title: String,
}
impl Window {
    pub fn new(title: &str, heading: &str) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            let class = wide("RemoteMcpWindow");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(procedure),
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                ..zeroed()
            };
            ensure!(RegisterClassW(&wc) != 0, "Cannot register window");
            RESTART.store(
                RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                Ordering::Relaxed,
            );
            let dpi = GetDpiForSystem() as i32;
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 500 * dpi / 96,
                bottom: 355 * dpi / 96,
            };
            AdjustWindowRect(&mut rect, style, 0);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide(title).as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                rect.right - rect.left,
                rect.bottom - rect.top,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            ensure!(!hwnd.is_null(), "Cannot create window");
            let banner = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                wide("Remote sharing").as_ptr(),
                WS_POPUP,
                8,
                8,
                250 * dpi / 96,
                36 * dpi / 96,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            ensure!(!banner.is_null(), "Cannot create sharing indicator");
            let font = |size: i32, weight| {
                CreateFontW(
                    -size * dpi / 96,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    wide("Segoe UI").as_ptr(),
                )
            };
            let mut ui = Self {
                hwnd,
                banner,
                font: font(15, 400),
                heading: font(23, 600),
                dpi,
                icon: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                    uCallbackMessage: TRAY,
                    ..zeroed()
                },
                installed: false,
                sharing: false,
                title: title.into(),
            };
            ui.add("STATIC", 1, heading, [24, 16, 452, 36], 0);
            ui.add(
                "BUTTON",
                STOP,
                "Sharing active  |  Stop sharing",
                [0, 0, 250, 36],
                WS_TABSTOP,
            );
            ensure!(
                !GetDlgItem(banner, STOP as i32).is_null(),
                "Cannot create stop control"
            );
            ui.button(HIDE, "Hide to tray", 24, 302, 205);
            ui.button(EXIT, "Exit", 352, 302, 124);
            ui.tray(false);
            ensure!(
                SetTimer(hwnd, 1, 200, None) != 0,
                "Cannot start window timer"
            );
            Ok(ui)
        }
    }
    fn add(&self, class: &str, id: usize, text: &str, rect: [i32; 4], style: u32) {
        let [x, y, w, h] = rect.map(|v| v * self.dpi / 96);
        unsafe {
            let child = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                if id == STOP { self.banner } else { self.hwnd },
                id as HMENU,
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            SendMessageW(
                child,
                WM_SETFONT,
                if id == 1 { self.heading } else { self.font } as usize,
                1,
            );
        }
    }
    pub fn label(&self, id: usize, text: &str, y: i32, height: i32) {
        self.add("STATIC", id, text, [24, y, 452, height], 0x80)
    }
    pub fn button(&self, id: usize, text: &str, x: i32, y: i32, width: i32) {
        self.add("BUTTON", id, text, [x, y, width, 34], WS_TABSTOP)
    }
    pub fn field(&self, id: usize, text: &str, y: i32) {
        self.add(
            "EDIT",
            id,
            text,
            [24, y, 452, 26],
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        );
    }
    pub fn text(&self, id: usize) -> String {
        unsafe {
            let mut buf = vec![0u16; 32768];
            let n = SendMessageW(
                GetDlgItem(self.hwnd, id as i32),
                WM_GETTEXT,
                buf.len(),
                buf.as_mut_ptr() as isize,
            );
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
    pub fn set(&self, id: usize, s: &str) {
        unsafe {
            SendMessageW(
                GetDlgItem(self.hwnd, id as i32),
                WM_SETTEXT,
                0,
                wide(s).as_ptr() as isize,
            );
        }
    }
    pub fn enable(&self, id: usize, on: bool) {
        unsafe {
            EnableWindow(GetDlgItem(self.hwnd, id as i32), on as i32);
        }
    }
    pub fn tray(&mut self, sharing: bool) {
        self.sharing = sharing;
        unsafe {
            self.icon.hIcon = LoadIconW(
                null_mut(),
                if sharing {
                    IDI_WARNING
                } else {
                    IDI_INFORMATION
                },
            );
            let tip = wide(&format!(
                "{}{}",
                self.title,
                if sharing { " - SHARING" } else { "" }
            ));
            self.icon.szTip[..tip.len()].copy_from_slice(&tip);
            self.installed = Shell_NotifyIconW(
                if self.installed { NIM_MODIFY } else { NIM_ADD },
                &self.icon,
            ) != 0;
            ShowWindow(
                self.banner,
                if sharing { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
            if !self.installed {
                self.show()
            }
        }
    }
    pub fn quit(&self) {
        unsafe { PostQuitMessage(0) }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
        }
    }
    fn menu(&self) -> usize {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, SHOW, wide("Show").as_ptr());
            if self.sharing {
                AppendMenuW(menu, MF_STRING, STOP, wide("Stop sharing").as_ptr());
            }
            AppendMenuW(menu, MF_STRING, EXIT, wide("Exit").as_ptr());
            let mut point = zeroed();
            GetCursorPos(&mut point);
            SetForegroundWindow(self.hwnd);
            let choice = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD,
                point.x,
                point.y,
                0,
                self.hwnd,
                null_mut(),
            );
            DestroyMenu(menu);
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            choice as usize
        }
    }
    pub fn run(mut self, visible: bool, mut handle: impl FnMut(&mut Self, usize)) {
        if visible || !self.installed {
            self.show()
        }
        unsafe {
            let mut msg = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                let mut command = match msg.message {
                    EVENT => msg.wParam,
                    WM_TIMER if msg.hwnd == self.hwnd => TICK,
                    _ => {
                        if IsDialogMessageW(self.hwnd, &msg) == 0 {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        continue;
                    }
                };
                if command == MENU {
                    command = self.menu()
                }
                match command {
                    SHOW => self.show(),
                    HIDE if self.installed => {
                        ShowWindow(self.hwnd, SW_HIDE);
                    }
                    HIDE | EXIT => break,
                    REFRESH => {
                        self.installed = false;
                        self.tray(self.sharing);
                    }
                    _ => handle(&mut self, command),
                }
            }
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.icon);
            DestroyWindow(self.banner);
            DestroyWindow(self.hwnd);
            DeleteObject(self.font);
            DeleteObject(self.heading);
        }
    }
}
