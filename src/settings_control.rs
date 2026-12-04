use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    },
    core::Result as WinResult,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LPARAM},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        WM_CLOSE,
    },
};

fn settings_window() -> Option<HWND> {
    unsafe extern "system" fn visit(
        hwnd: windows_sys::Win32::Foundation::HWND,
        out: LPARAM,
    ) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut pid = 0;
            // Settings may be a CoreWindow inside an ApplicationFrameHost window.
            let core = FindWindowExW(
                hwnd,
                std::ptr::null_mut(),
                windows_sys::w!("Windows.UI.Core.CoreWindow"),
                std::ptr::null(),
            );
            GetWindowThreadProcessId(if core.is_null() { hwnd } else { core }, &mut pid);
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return 1;
            }
            let mut path = [0u16; 512];
            let mut len = path.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok != 0
                && String::from_utf16_lossy(&path[..len as usize])
                    .rsplit('\\')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case("SystemSettings.exe"))
            {
                *(out as *mut HWND) = HWND(hwnd);
                return 0;
            }
            1
        }
    }
    let mut window = HWND::default();
    unsafe {
        EnumWindows(Some(visit), (&raw mut window) as isize);
    }
    (!window.is_invalid()).then_some(window)
}

fn find(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    id: &str,
) -> WinResult<IUIAutomationElement> {
    unsafe {
        let condition =
            ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))?;
        root.FindFirst(TreeScope_Descendants, &condition)
    }
}

fn read(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    index: usize,
    id: &str,
) -> Option<(IUIAutomationElement, bool)> {
    unsafe {
        if index == 5 {
            for (id, on) in [
                (
                    "SystemSettings_Display_BlueLight_ManualToggleOff_Button",
                    true,
                ),
                (
                    "SystemSettings_Display_BlueLight_ManualToggleOn_Button",
                    false,
                ),
            ] {
                if let Ok(item) = find(ui, root, id) {
                    return Some((item, on));
                }
            }
            return None;
        }
        let item = match find(ui, root, id) {
            Ok(item) => item,
            Err(_) if index == 4 => {
                let label = find(
                    ui,
                    root,
                    "SystemSettings_PowerAndBattery_EnergySaver_ValueTextBlock",
                )
                .ok()?;
                let parent = ui.RawViewWalker().ok()?.GetParentElement(&label).ok()?;
                let p: IUIAutomationExpandCollapsePattern = parent
                    .GetCurrentPatternAs(UIA_ExpandCollapsePatternId)
                    .ok()?;
                if p.CurrentExpandCollapseState().ok()? == ExpandCollapseState_Collapsed {
                    p.Expand().ok()?;
                }
                return None;
            }
            Err(_) => return None,
        };
        let pattern: IUIAutomationTogglePattern =
            item.GetCurrentPatternAs(UIA_TogglePatternId).ok()?;
        match pattern.CurrentToggleState().ok()? {
            s if s == ToggleState_On => Some((item, true)),
            s if s == ToggleState_Off => Some((item, false)),
            _ => None,
        }
    }
}

pub fn toggle(index: usize) -> Result<bool, String> {
    let (page, id) = match index {
        3 => (
            "network-airplanemode",
            "SystemSettings_Radio_IsAirplaneModeEnabled_SettingsApp_ToggleSwitch",
        ),
        4 => (
            "powersleep",
            "SystemSettings_PowerAndBattery_EnergySaverAlwaysOn_ToggleSwitch",
        ),
        5 => ("nightlight", ""),
        6 => (
            "notifications",
            "SystemSettings_Notifications_QuietHours_MuteNotification_Enabled_ToggleSwitch",
        ),
        _ => return Err("不可用".into()),
    };
    let ui: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| e.to_string())?;
    let before = settings_window();
    use windows::{Foundation::Uri, System::Launcher, core::HSTRING};
    let uri =
        Uri::CreateUri(&HSTRING::from(format!("ms-settings:{page}"))).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if Launcher::LaunchUriAsync(&uri)
            .and_then(|op| op.get())
            .unwrap_or(false)
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err("无法打开系统设置".into());
        }
        thread::sleep(Duration::from_millis(200));
    }
    let mut original = None;
    let mut window = None;
    let result = loop {
        if Instant::now() >= deadline {
            break Err(if original.is_some() {
                "系统未确认切换"
            } else {
                "不可用"
            }
            .into());
        }
        thread::sleep(Duration::from_millis(100));
        if window.is_none() {
            window = settings_window();
        }
        let Some(hwnd) = window else { continue };
        let Ok(root) = (unsafe { ui.ElementFromHandle(hwnd) }) else {
            window = None;
            continue;
        };
        let Some((item, enabled)) = read(&ui, &root, index, id) else {
            continue;
        };
        if let Some(previous) = original {
            if enabled != previous {
                break Ok(enabled);
            }
            continue;
        }
        if !unsafe { item.CurrentIsEnabled() }.is_ok_and(|v| v.as_bool()) {
            break Err("不可用".into());
        }
        let action = unsafe {
            if index == 5 {
                item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .and_then(|p| p.Invoke())
            } else {
                item.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .and_then(|p| p.Toggle())
            }
        };
        if let Err(e) = action {
            break Err(e.to_string());
        }
        original = Some(enabled);
    };
    if before.is_none()
        && let Some(hwnd) = window
    {
        unsafe {
            PostMessageW(hwnd.0, WM_CLOSE, 0, 0);
        }
    }
    result
}
