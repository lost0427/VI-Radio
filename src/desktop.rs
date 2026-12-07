use crate::tray::{self, Action};
use gpui_kit::{App, RenderImage, Window};
use image::{Frame, RgbaImage};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io,
    mem::size_of,
    ptr,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

static ACTIONS: OnceLock<async_channel::Sender<Action>> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
pub static PLAYING: AtomicBool = AtomicBool::new(false);
const HOTKEY: i32 = 81;

pub fn hwnd(window: &Window) -> HWND {
    match HasWindowHandle::window_handle(window)
        .expect("Windows handle")
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as HWND,
        _ => unreachable!(),
    }
}

unsafe extern "system" fn messages(
    w: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let action = match msg {
        WM_ACTIVATEAPP if wp == 0 => {
            if let Some(tx) = ACTIONS.get() {
                let _ = tx.try_send(Action::Deactivated);
            }
            return unsafe { DefSubclassProc(w, msg, wp, lp) };
        }
        WM_HOTKEY if wp == HOTKEY as usize => Some(Action::Toggle),
        tray::CALLBACK => match lp as u32 & 0xffff {
            NIN_SELECT | WM_LBUTTONUP | 0x401 => Some(Action::Show),
            WM_CONTEXTMENU | WM_RBUTTONUP => {
                let mut position = POINT {
                    x: wp as i16 as i32,
                    y: (wp >> 16) as i16 as i32,
                };
                if lp as u32 == WM_RBUTTONUP || position.x == -1 && position.y == -1 {
                    unsafe {
                        GetCursorPos(&mut position);
                    }
                }
                tray::popup(w, position, PLAYING.load(Ordering::Relaxed))
            }
            _ => None,
        },
        WM_NCDESTROY => {
            tray::remove(w);
            unsafe {
                UnregisterHotKey(w, HOTKEY);
            }
            return unsafe { DefSubclassProc(w, msg, wp, lp) };
        }
        msg if msg != 0 && TASKBAR_CREATED.get() == Some(&msg) => {
            let _ = tray::add(w);
            None
        }
        _ => return unsafe { DefSubclassProc(w, msg, wp, lp) },
    };
    if let (Some(action), Some(tx)) = (action, ACTIONS.get()) {
        let _ = tx.try_send(action);
    }
    0
}

pub fn install(w: HWND) -> io::Result<async_channel::Receiver<Action>> {
    let (tx, rx) = async_channel::unbounded();
    unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")));
        if SetWindowSubclass(w, Some(messages), 1, 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        let style = GetWindowLongW(w, GWL_STYLE);
        SetWindowLongW(
            w,
            GWL_STYLE,
            (style as u32 & !WS_OVERLAPPEDWINDOW | WS_POPUP) as i32,
        );
    }
    let _ = ACTIONS.set(tx);
    Ok(rx)
}

pub fn register(w: HWND, binding: &str) -> io::Result<()> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in binding.to_ascii_lowercase().split('-') {
        match part {
            "ctrl" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            s if key.is_none() => {
                key = match s {
                    "space" => Some(VK_SPACE as u32),
                    "tab" => Some(VK_TAB as u32),
                    s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                        Some(s.as_bytes()[0].to_ascii_uppercase() as u32)
                    }
                    _ => s
                        .strip_prefix('f')
                        .and_then(|n| n.parse::<u32>().ok())
                        .filter(|n| (1..=24).contains(n))
                        .map(|n| VK_F1 as u32 + n - 1),
                };
                if key.is_none() {
                    return Err(io::Error::other("无效的全局快捷键"));
                }
            }
            _ => return Err(io::Error::other("无效的全局快捷键")),
        }
    }
    let key = key.ok_or_else(|| io::Error::other("请选择主键"))?;
    if unsafe { RegisterHotKey(w, HOTKEY, mods, key) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn rebind(w: HWND, binding: &str, old: &str) -> io::Result<()> {
    unsafe {
        UnregisterHotKey(w, HOTKEY);
    }
    if let Err(e) = register(w, binding) {
        let _ = register(w, old);
        return Err(e);
    }
    Ok(())
}
pub fn click_sound() {
    std::thread::spawn(|| unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::Beep(940, 18);
    });
}

pub fn monitor(owner: HWND) -> RECT {
    unsafe {
        let display = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(display, &mut info);
        info.rcMonitor
    }
}

pub fn is_shown(w: HWND) -> bool {
    unsafe { IsWindowVisible(w) != 0 && IsIconic(w) == 0 }
}

pub fn show(window: &mut Window, area: RECT, cx: &mut App) {
    let w = hwnd(window);
    unsafe {
        if IsIconic(w) != 0 {
            ShowWindow(w, SW_RESTORE);
        }
        let dest = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
        if MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) != dest {
            // Let WM_DPICHANGED apply its suggested bounds before sizing the overlay.
            SetWindowPos(
                w,
                ptr::null_mut(),
                area.left,
                area.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        SetWindowPos(
            w,
            HWND_TOPMOST,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
        SetForegroundWindow(w);
    }
    // Native placement can deliver resize notifications while GPUI is building or updating the view.
    window.bounds_changed(cx);
}

pub fn hide(w: HWND, restore_focus: Option<HWND>) {
    unsafe {
        SetWindowPos(
            w,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
        if let Some(previous) = restore_focus.filter(|&hwnd| IsWindow(hwnd) != 0) {
            SetForegroundWindow(previous);
        }
    }
}

pub fn exclude_capture(w: HWND, live: bool) -> bool {
    unsafe {
        SetWindowDisplayAffinity(
            w,
            if live {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            },
        ) != 0
    }
}

pub fn backdrop(area: RECT, strength: f32) -> Option<Arc<RenderImage>> {
    let (sw, sh) = (area.right - area.left, area.bottom - area.top);
    let reduction = if strength <= 0.0 { 1 } else { 6 };
    let (w, h) = ((sw / reduction).max(1), (sh / reduction).max(1));
    let mut bytes = vec![0u8; w as usize * h as usize * 4];
    let ok = unsafe {
        let screen = GetDC(ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp);
        SetStretchBltMode(dc, HALFTONE);
        let copied = StretchBlt(dc, 0, 0, w, h, screen, area.left, area.top, sw, sh, SRCCOPY);
        SelectObject(dc, old);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        let lines = GetDIBits(
            dc,
            bmp,
            0,
            h as u32,
            bytes.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(ptr::null_mut(), screen);
        copied != 0 && lines == h
    };
    if !ok {
        return None;
    }
    for pixel in bytes.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let mut im = RgbaImage::from_raw(w as u32, h as u32, bytes)?;
    if strength > 0.0 {
        im = image::imageops::fast_blur(&im, strength / reduction as f32);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(im)])))
}
