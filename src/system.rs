use serde_json::{Value, json};
use std::{
    ptr,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use vi_radio::apartment::Apartment;
use windows::{
    Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
    UI::Notifications::{ToastNotificationManager, ToastNotificationMode},
    Win32::{
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
};
use windows_sys::{Win32::System::Registry::*, core::w};

#[path = "quiet_hours.rs"]
mod quiet_hours;
#[path = "settings_control.rs"]
mod settings_control;

fn mute(target: Option<bool>) -> windows::core::Result<bool> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoint: IAudioEndpointVolume = devices
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)?;
        if let Some(on) = target {
            endpoint.SetMute(on, ptr::null())?;
        }
        Ok(endpoint.GetMute()?.as_bool())
    }
}

fn radio_enabled(state: RadioState) -> Option<bool> {
    match state {
        RadioState::On => Some(true),
        RadioState::Off => Some(false),
        _ => None,
    }
}

fn power_flag(path: *const u16, name: *const u16) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            path,
            name,
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

fn night() -> Option<bool> {
    let mut bytes = [0u8; 512];
    let mut size = bytes.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(
                r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate"
            ),
            w!("Data"),
            RRF_RT_REG_BINARY,
            ptr::null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    night_state(&bytes[..size as usize])
}

fn night_state(data: &[u8]) -> Option<bool> {
    data.windows(4)
        .enumerate()
        .filter(|(_, tag)| *tag == [0x43, 0x42, 1, 0])
        .find_map(|(i, _)| match &data[i + 4..] {
            [0x10, 0, 0xd0, 0x0a, ..] => Some(true),
            [0xd0, 0x0a, ..] => Some(false),
            _ => None,
        })
}

#[cfg(test)]
#[test]
fn nested_night_state_record() {
    assert_eq!(
        night_state(&[0x43, 0x42, 1, 0, 0xa, 2, 0x43, 0x42, 1, 0, 0xd0, 0xa]),
        Some(false)
    );
    assert_eq!(
        night_state(&[0x43, 0x42, 1, 0, 0x10, 0, 0xd0, 0xa]),
        Some(true)
    );
    assert_eq!(night_state(&[0x43, 0x42, 1, 0]), None);
}

fn snapshot() -> Value {
    let (mut wifi, mut bluetooth) = (None, None);
    if let Ok(radios) = Radio::GetRadiosAsync().and_then(|op| op.get()) {
        for radio in radios {
            let state = radio.State().ok().and_then(radio_enabled);
            match radio.Kind() {
                Ok(RadioKind::WiFi) if wifi.is_none() => wifi = state,
                Ok(RadioKind::Bluetooth) if bluetooth.is_none() => bluetooth = state,
                _ => {}
            }
        }
    }
    let airplane = power_flag(
        w!(r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState"),
        ptr::null(),
    )
    .map(|v| v != 0);
    let energy = match power_flag(
        w!(r"SYSTEM\CurrentControlSet\Control\Power"),
        w!("EnergySaverState"),
    ) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    };
    let quiet = ToastNotificationManager::GetDefault()
        .and_then(|m| m.NotificationMode())
        .ok()
        .map(|s| s != ToastNotificationMode::Unrestricted);
    json!({"wifi":wifi,"bluetooth":bluetooth,"airplane":airplane,"energy":energy,"night":night(),"quiet":quiet,"mute":mute(None).ok()})
}

pub struct Monitor {
    pub events: Receiver<Value>,
    _stop: Sender<()>,
}
impl Monitor {
    pub fn start() -> Self {
        let (send, events) = mpsc::channel();
        let (stop, cancel) = mpsc::channel();
        thread::spawn(move || {
            let Ok(_apartment) = Apartment::enter() else {
                return;
            };
            loop {
                if send.send(snapshot()).is_err()
                    || cancel.recv_timeout(Duration::from_secs(2))
                        != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    break;
                }
            }
        });
        Self {
            events,
            _stop: stop,
        }
    }
}

fn set_radio(kind: RadioKind, on: bool) -> Result<bool, String> {
    let err = |e: windows::core::Error| e.to_string();
    let access = Radio::RequestAccessAsync()
        .and_then(|op| op.get())
        .map_err(err)?;
    if access != RadioAccessStatus::Allowed {
        return Err("系统拒绝切换".into());
    }
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.get())
        .map_err(err)?;
    let (radio, previous) = radios
        .into_iter()
        .find_map(|r| {
            if r.Kind().ok()? != kind {
                return None;
            }
            let on = radio_enabled(r.State().ok()?)?;
            Some((r, on))
        })
        .ok_or("不可用")?;
    if previous == on {
        return Ok(on);
    }
    let target = if on { RadioState::On } else { RadioState::Off };
    if radio
        .SetStateAsync(target)
        .and_then(|op| op.get())
        .map_err(err)?
        != RadioAccessStatus::Allowed
    {
        return Err("系统拒绝切换".into());
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if radio.State().map_err(err)? == target {
            return Ok(on);
        }
        if Instant::now() >= deadline {
            return Err("系统未确认切换".into());
        }
        thread::sleep(Duration::from_millis(15));
    }
}

// A synchronous shell or UI Automation call can outlive its own polling deadline.
pub fn run_worker(i: usize, target: bool) -> Result<bool, String> {
    use std::{io::Read, process::Stdio};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = vi_radio::player::hidden(exe)
        .args(["--set-control", &i.to_string(), &target.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err("系统开关进程已退出".into());
            }
            let mut reply = String::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut reply)
                .map_err(|e| e.to_string())?;
            return serde_json::from_str(&reply).map_err(|e| e.to_string())?;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("系统未确认切换".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn control(i: usize, target: bool) -> Result<bool, String> {
    Apartment::enter()
        .map_err(|e| e.to_string())
        .and_then(|_apartment| match i {
            1 => set_radio(RadioKind::WiFi, target),
            2 => set_radio(RadioKind::Bluetooth, target),
            3..=5 => settings_control::set(i, target),
            6 => match quiet_hours::set(target) {
                Ok(on) => Ok(on),
                Err(e) if matches!(e.code().0 as u32, 0x80040154 | 0x80004002) => {
                    settings_control::set(i, target)
                }
                Err(e) => Err(e.to_string()),
            },
            7 => mute(Some(target)).map_err(|e| e.to_string()),
            _ => Err("不可用".into()),
        })
}
const STATE_KEYS: [&str; 8] = [
    "",
    "wifi",
    "bluetooth",
    "airplane",
    "energy",
    "night",
    "quiet",
    "mute",
];

pub fn set_state(data: &mut Value, i: usize, enabled: bool) {
    data[STATE_KEYS[i]] = enabled.into();
}

pub fn state(data: &Value, i: usize) -> Option<bool> {
    data.get(*STATE_KEYS.get(i)?)?.as_bool()
}
pub fn metric(data: &Value, i: usize) -> String {
    let key = [
        "brand", "user", "brand", "battery", "cpu", "memory", "disk", "rx", "tx", "gpu", "vram",
    ][i];
    if i <= 2 {
        return data[key].as_str().unwrap_or("…").into();
    }
    if i == 3 {
        return match data[key].as_str() {
            Some("NotPresent") => "交流电源".into(),
            Some(s) => {
                let label = match s {
                    "Charging" => "充电中",
                    "Discharging" => "使用电池",
                    _ => "已接通电源",
                };
                data["percent"]
                    .as_u64()
                    .map_or_else(|| label.to_string(), |p| format!("{label}  {p}%"))
            }
            None => "—".into(),
        };
    }
    let Some(v) = data[key].as_f64() else {
        return "—".into();
    };
    match i {
        7 | 8 if v < 1048576. => format!("{:.1} KiB/s", v / 1024.),
        7 | 8 => format!("{:.1} MiB/s", v / 1048576.),
        10 => format!("{:.2} GiB", v / 1073741824.),
        _ => format!("{v:.0}%"),
    }
}
