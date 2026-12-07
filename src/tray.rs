use std::{
    io,
    mem::size_of,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, POINT},
        System::Threading::CreateMutexW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub fn acquire_instance() -> io::Result<Option<OwnedHandle>> {
    unsafe {
        let handle = CreateMutexW(ptr::null(), 0, w!("Local\\VI-Radio.Desktop"));
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let lock = OwnedHandle::from_raw_handle(handle);
        if existing {
            drop(lock);
            MessageBoxW(
                ptr::null_mut(),
                w!("VI-Radio 已在运行。"),
                w!("VI-Radio"),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
            );
            return Ok(None);
        }
        Ok(Some(lock))
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Toggle,
    Deactivated,
    Show,
    Settings,
    Stop,
    Quit,
}

pub const CALLBACK: u32 = WM_APP + 81;
const TRAY_ID: u32 = 1;

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    }
}

pub fn add(hwnd: HWND) -> io::Result<()> {
    let bytes = include_bytes!("../assets/tray.png");
    unsafe {
        let icon =
            CreateIconFromResourceEx(bytes.as_ptr(), bytes.len() as u32, 1, 0x30000, 0, 0, 0);
        if icon.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut item = data(hwnd);
        item.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        item.hIcon = icon;
        item.uCallbackMessage = CALLBACK;
        for (slot, ch) in item.szTip.iter_mut().zip("VI-Radio".encode_utf16()) {
            *slot = ch;
        }
        let added = Shell_NotifyIconW(NIM_ADD, &item) != 0;
        DestroyIcon(icon);
        if !added {
            return Err(io::Error::other("无法添加托盘图标"));
        }
        item.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &item);
    }
    Ok(())
}

pub fn remove(hwnd: HWND) {
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

pub fn popup(hwnd: HWND, position: POINT, playing: bool) -> Option<Action> {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            1,
            if crate::desktop::is_shown(hwnd) {
                w!("收起界面")
            } else {
                w!("显示界面")
            },
        );
        AppendMenuW(menu, MF_STRING, 2, w!("设置"));
        AppendMenuW(
            menu,
            if playing { MF_STRING } else { MF_GRAYED },
            3,
            w!("停止播放"),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, 4, w!("退出软件"));
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match selected {
            1 => Some(Action::Toggle),
            2 => Some(Action::Settings),
            3 => Some(Action::Stop),
            4 => Some(Action::Quit),
            _ => None,
        }
    }
}
