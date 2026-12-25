use crate::i18n;
use crate::settings::{self, WidgetPosition};
use crate::state::{to_wide_null, WM_TRAY_ICON};
use crate::updater::UpdateStatus;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, GetCursorPos, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenuEx, HICON, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub const CMD_LYRICS: u32 = 1;
pub const CMD_STARTUP: u32 = 2;
pub const CMD_REFRESH: u32 = 4;
pub const CMD_EXIT: u32 = 5;
pub const CMD_POS_LEFT: u32 = 6;
pub const CMD_POS_RIGHT: u32 = 7;
pub const CMD_CONTROLS: u32 = 8;
pub const CMD_SETTINGS: u32 = 9;
pub const CMD_UPDATE: u32 = 10;
pub const CMD_COPY_TRACK: u32 = 11;
pub const CMD_FOCUS_APP: u32 = 12;

pub struct TrayIcon {
    pub hwnd: HWND,
    hicon: HICON,
    owns_icon: bool,
    nid: NOTIFYICONDATAW,
    pub taskbar_created_msg: u32,
}

impl TrayIcon {
    pub fn new(
        wndproc: unsafe extern "system" fn(
            HWND,
            u32,
            WPARAM,
            LPARAM,
        ) -> windows::Win32::Foundation::LRESULT,
    ) -> windows::core::Result<Self> {
        unsafe {
            let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
            let class_name = to_wide_null("NuggetyTray");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                log::debug!(
                    target: "tray",
                    "RegisterClassW (tray) failed (last error {})",
                    windows::Win32::Foundation::GetLastError().0
                );
            }

            // Hidden top-level tool window (NOT HWND_MESSAGE) so TrackPopupMenuEx
            // foreground/dismissal and TaskbarCreated broadcasts work properly.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                HWND::default(),
                None,
                hinst,
                None,
            )?;

            let tb_msg = RegisterWindowMessageW(PCWSTR(to_wide_null("TaskbarCreated").as_ptr()));
            let (hicon, owns_icon) = crate::icon::create_app_hicon(32);

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: hicon,
                ..Default::default()
            };
            let tip = "Nuggety";
            for (i, u) in tip.encode_utf16().take(127).enumerate() {
                nid.szTip[i] = u;
            }

            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                log::warn!(target: "tray", "Shell_NotifyIconW(NIM_ADD) failed");
            }

            Ok(Self {
                hwnd,
                hicon,
                owns_icon,
                nid,
                taskbar_created_msg: tb_msg,
            })
        }
    }

    pub fn re_add(&self) {
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &self.nid).as_bool() {
                log::warn!(target: "tray", "Shell_NotifyIconW re-add failed");
            }
        }
    }

    pub fn is_left_click(lparam: LPARAM) -> bool {
        (lparam.0 & 0xFFFF) as u32 == WM_LBUTTONUP
    }

    pub fn is_context_click(lparam: LPARAM) -> bool {
        let msg = (lparam.0 & 0xFFFF) as u32;
        msg == WM_RBUTTONUP || msg == WM_CONTEXTMENU
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if !Shell_NotifyIconW(NIM_DELETE, &self.nid).as_bool() {
                log::debug!(target: "tray", "Shell_NotifyIconW(NIM_DELETE) failed");
            }
            if self.owns_icon && !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub fn enable_dark_menus() {
    unsafe {
        let uxtheme = to_wide_null("uxtheme.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(uxtheme.as_ptr())) else {
            return;
        };
        // Ordinal 135: SetPreferredAppMode(AllowDark = 1) so menus follow Windows theme
        if let Some(proc_fn) = GetProcAddress(hmod, PCSTR(135usize as *const u8)) {
            let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 =
                std::mem::transmute(proc_fn);
            if set_preferred_app_mode(1) < 0 {
                log::debug!(target: "tray", "SetPreferredAppMode returned a negative value");
            }
        }
        // Ordinal 136: FlushMenuThemes()
        if let Some(proc_fn) = GetProcAddress(hmod, PCSTR(136usize as *const u8)) {
            let flush_menu_themes: unsafe extern "system" fn() = std::mem::transmute(proc_fn);
            flush_menu_themes();
        }
    }
}

pub fn show_context_menu(
    owner_hwnd: HWND,
    update_status: &UpdateStatus,
    has_active_track: bool,
) -> u32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let s = i18n::strings();
        let pos = settings::get_widget_position();

        let lyrics_flags = MF_STRING
            | if settings::get_show_lyrics() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        let controls_flags = MF_STRING
            | if settings::get_show_controls() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        let startup_flags = MF_STRING
            | if settings::is_startup_enabled() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };

        // 1. Primary section
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_SETTINGS as usize,
            PCWSTR(to_wide_null(s.menu_settings).as_ptr()),
        );
        let _ = SetMenuDefaultItem(menu, CMD_SETTINGS, 0);

        if has_active_track {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_COPY_TRACK as usize,
                PCWSTR(to_wide_null(s.copy_track_info).as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_FOCUS_APP as usize,
                PCWSTR(to_wide_null(s.focus_app_label).as_ptr()),
            );
        }

        // 2. Widget & layout section
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            lyrics_flags,
            CMD_LYRICS as usize,
            PCWSTR(to_wide_null(s.show_lyrics).as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            controls_flags,
            CMD_CONTROLS as usize,
            PCWSTR(to_wide_null(s.show_controls).as_ptr()),
        );

        if let Ok(pos_menu) = CreatePopupMenu() {
            let left_flags = MF_STRING
                | if pos == WidgetPosition::Left {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let right_flags = MF_STRING
                | if pos == WidgetPosition::Right {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let _ = AppendMenuW(
                pos_menu,
                left_flags,
                CMD_POS_LEFT as usize,
                PCWSTR(to_wide_null(s.pos_left).as_ptr()),
            );
            let _ = AppendMenuW(
                pos_menu,
                right_flags,
                CMD_POS_RIGHT as usize,
                PCWSTR(to_wide_null(s.pos_right).as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                pos_menu.0 as usize,
                PCWSTR(to_wide_null(s.position).as_ptr()),
            );
        }
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_REFRESH as usize,
            PCWSTR(to_wide_null(s.refresh_position).as_ptr()),
        );

        // 3. System & update section
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            startup_flags,
            CMD_STARTUP as usize,
            PCWSTR(to_wide_null(s.start_with_windows).as_ptr()),
        );

        let (update_label, update_flags) = match update_status {
            UpdateStatus::Available(info) => (
                format!("{} (v{})", s.menu_update_install, info.version),
                MF_STRING,
            ),
            UpdateStatus::Checking => (s.update_btn_checking.to_string(), MF_STRING | MF_GRAYED),
            UpdateStatus::Downloading { percent, .. } => (
                format!("{} ({percent}%)", s.update_title_downloading),
                MF_STRING | MF_GRAYED,
            ),
            UpdateStatus::Installing { .. } => {
                (s.update_title_installing.to_string(), MF_STRING | MF_GRAYED)
            }
            UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error(_) => {
                (s.update_btn_check.to_string(), MF_STRING)
            }
        };
        let _ = AppendMenuW(
            menu,
            update_flags,
            CMD_UPDATE as usize,
            PCWSTR(to_wide_null(&update_label).as_ptr()),
        );

        // 4. Exit
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_EXIT as usize,
            PCWSTR(to_wide_null(s.exit).as_ptr()),
        );

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner_hwnd);

        let selected = TrackPopupMenuEx(
            menu,
            (TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            owner_hwnd,
            None,
        );
        let _ = PostMessageW(owner_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        selected.0 as u32
    }
}

pub unsafe fn default_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
