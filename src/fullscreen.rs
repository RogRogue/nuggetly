use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible,
};
const FULLSCREEN_TOLERANCE_PX: i32 = 2;

/// Pure check: does a window rect cover its monitor (within a small border tolerance)?
pub(crate) fn rect_covers_monitor(window: RECT, monitor: RECT) -> bool {
    if window.right <= window.left || window.bottom <= window.top {
        return false;
    }
    let tol = FULLSCREEN_TOLERANCE_PX;
    (window.left - monitor.left).abs() <= tol
        && (window.top - monitor.top).abs() <= tol
        && (window.right - monitor.right).abs() <= tol
        && (window.bottom - monitor.bottom).abs() <= tol
}

pub(crate) fn rects_equal(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Returns the monitor rect of the foreground window if it covers that monitor fully.
pub(crate) unsafe fn detect_fullscreen_monitor() -> Option<RECT> {
    let hwnd = GetForegroundWindow();
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return None;
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return None;
    }

    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return None;
    }

    let mut buf = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut buf);
    if len > 0 {
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return None;
        }
    }

    let mut rect = RECT::default();
    let got = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut rect as *mut RECT as *mut std::ffi::c_void,
        std::mem::size_of::<RECT>() as u32,
    )
    .is_ok();
    if !got && GetWindowRect(hwnd, &mut rect).is_err() {
        return None;
    }

    let monitor = monitor_rect_for_hwnd(hwnd)?;
    if rect_covers_monitor(rect, monitor) {
        Some(monitor)
    } else {
        None
    }
}

pub(crate) unsafe fn monitor_rect_for_hwnd(hwnd: HWND) -> Option<RECT> {
    if hwnd.0.is_null() {
        return None;
    }
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if mon.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut info).as_bool() {
        Some(info.rcMonitor)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }

    #[test]
    fn fullscreen_bounds_detection() {
        let monitor = rect(0, 0, 1920, 1080);
        assert!(rect_covers_monitor(monitor, monitor));
        // 2px over (borderless fullscreen overflow) and 2px under are within tolerance.
        assert!(rect_covers_monitor(rect(-2, -2, 1922, 1082), monitor));
        assert!(rect_covers_monitor(rect(2, 2, 1918, 1078), monitor));
        // 3px off is not fullscreen.
        assert!(!rect_covers_monitor(rect(-3, 0, 1920, 1080), monitor));
        // Maximized regular window only covers the work area (taskbar reserves ~40px).
        assert!(!rect_covers_monitor(rect(0, 0, 1920, 1040), monitor));
        // Small window is not fullscreen.
        assert!(!rect_covers_monitor(rect(100, 100, 800, 600), monitor));
        // Monitor on the right side of a multi-monitor setup.
        let right_monitor = rect(1920, 0, 3840, 1080);
        assert!(rect_covers_monitor(
            rect(1920, 0, 3840, 1080),
            right_monitor
        ));
        assert!(!rect_covers_monitor(
            rect(1920, 0, 3840, 1040),
            right_monitor
        ));
        // Degenerate/empty rects never count.
        assert!(!rect_covers_monitor(rect(0, 0, 0, 0), monitor));
    }

}
