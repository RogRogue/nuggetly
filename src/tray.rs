use crate::i18n;
use crate::settings::{self, WidgetPosition};
use crate::state::{to_wide_null, WM_TRAY_ICON};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, GetCursorPos, LoadIconW, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenuEx, HICON, HWND_MESSAGE,
    IDI_APPLICATION, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CONTEXTMENU,
    WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

pub const CMD_LYRICS: u32 = 1;
pub const CMD_STARTUP: u32 = 2;
pub const CMD_OPEN_SPOTIFY: u32 = 3;
pub const CMD_REFRESH: u32 = 4;
pub const CMD_EXIT: u32 = 5;
pub const CMD_POS_LEFT: u32 = 6;
pub const CMD_POS_RIGHT: u32 = 7;

pub struct TrayIcon {
    pub hwnd: HWND,
    hicon: HICON,
    owns_icon: bool,
    nid: NOTIFYICONDATAW,
    pub taskbar_created_msg: u32,
}

impl TrayIcon {
    pub fn new(wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT) -> windows::core::Result<Self> {
        unsafe {
            let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
            let class_name = to_wide_null("SpotifyTaskbarWidgetRsTray");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                hinst,
                None,
            )?;

            let tb_msg = RegisterWindowMessageW(PCWSTR(to_wide_null("TaskbarCreated").as_ptr()));
            let (hicon, owns_icon) = create_minimal_tray_icon();

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: hicon,
                ..Default::default()
            };
            let tip = "Spotify Taskbar Widget";
            for (i, u) in tip.encode_utf16().take(127).enumerate() {
                nid.szTip[i] = u;
            }

            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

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
            let _ = Shell_NotifyIconW(NIM_ADD, &self.nid);
        }
    }

    pub fn is_dblclick(lparam: LPARAM) -> bool {
        (lparam.0 & 0xFFFF) as u32 == WM_LBUTTONDBLCLK
    }

    pub fn is_context_click(lparam: LPARAM) -> bool {
        let msg = (lparam.0 & 0xFFFF) as u32;
        msg == WM_RBUTTONUP || msg == WM_CONTEXTMENU
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.nid);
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
        // Ordinal 135: SetPreferredAppMode(ForceDark = 2)
        if let Some(proc_fn) = GetProcAddress(hmod, PCSTR(135usize as *const u8)) {
            let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 =
                std::mem::transmute(proc_fn);
            let _ = set_preferred_app_mode(2);
        }
        // Ordinal 136: FlushMenuThemes()
        if let Some(proc_fn) = GetProcAddress(hmod, PCSTR(136usize as *const u8)) {
            let flush_menu_themes: unsafe extern "system" fn() = std::mem::transmute(proc_fn);
            flush_menu_themes();
        }
    }
}

pub fn show_context_menu(owner_hwnd: HWND) -> u32 {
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
        let startup_flags = MF_STRING
            | if settings::is_startup_enabled() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };

        let _ = AppendMenuW(
            menu,
            lyrics_flags,
            CMD_LYRICS as usize,
            PCWSTR(to_wide_null(s.show_lyrics).as_ptr()),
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
            startup_flags,
            CMD_STARTUP as usize,
            PCWSTR(to_wide_null(s.start_with_windows).as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_SPOTIFY as usize,
            PCWSTR(to_wide_null(s.open_spotify).as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_REFRESH as usize,
            PCWSTR(to_wide_null(s.refresh_position).as_ptr()),
        );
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

fn create_minimal_tray_icon() -> (HICON, bool) {
    const SIZE: usize = 32;
    const HEADER: usize = 40;
    const COLOR_BYTES: usize = SIZE * SIZE * 4;
    const MASK_BYTES: usize = 4 * SIZE;
    let mut dib = vec![0u8; HEADER + COLOR_BYTES + MASK_BYTES];

    dib[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(SIZE as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&((SIZE * 2) as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&(1u16).to_le_bytes());
    dib[14..16].copy_from_slice(&(32u16).to_le_bytes());
    dib[20..24].copy_from_slice(&((COLOR_BYTES + MASK_BYTES) as u32).to_le_bytes());

    let cx = 15.5_f64;
    let cy = 15.5_f64;
    let outer_r = 13.5_f64;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let alpha = (outer_r + 0.7 - dist).clamp(0.0, 1.0);
            if alpha <= 0.001 {
                continue;
            }

            let mut r = 29.0;
            let mut g = 185.0;
            let mut b = 84.0;

            let wave = wave_intensity(x as f64, y as f64, cx, 23.0, 12.2, 1.25, 7.6)
                .max(wave_intensity(x as f64, y as f64, cx, 24.5, 9.6, 1.15, 6.2))
                .max(wave_intensity(x as f64, y as f64, cx, 26.0, 7.1, 1.0, 4.8));
            if wave > 0.0 {
                r = r * (1.0 - wave) + 20.0 * wave;
                g = g * (1.0 - wave) + 20.0 * wave;
                b = b * (1.0 - wave) + 20.0 * wave;
            }

            let row = (SIZE - 1) - y;
            let idx = HEADER + (row * SIZE + x) * 4;
            dib[idx] = b.round() as u8;
            dib[idx + 1] = g.round() as u8;
            dib[idx + 2] = r.round() as u8;
            dib[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    unsafe {
        if let Ok(hicon) = CreateIconFromResourceEx(&dib, true, 0x00030000, SIZE as i32, SIZE as i32, windows::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR) {
            if !hicon.is_invalid() {
                return (hicon, true);
            }
        }
        let fallback = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        (fallback, false)
    }
}

fn wave_intensity(x: f64, y: f64, acx: f64, acy: f64, radius: f64, half_w: f64, half_span: f64) -> f64 {
    if (x - acx).abs() > half_span || y >= acy {
        return 0.0;
    }
    let dx = x - acx;
    let dy = y - acy;
    let d = ((dx * dx + dy * dy).sqrt() - radius).abs();
    let edge = ((half_span - (x - acx).abs()) / 1.2).clamp(0.0, 1.0);
    ((half_w + 0.5 - d) / 1.0).clamp(0.0, 1.0) * edge
}

pub unsafe fn default_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
