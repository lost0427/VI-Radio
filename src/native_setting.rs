use std::{
    ffi::c_void,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    core::{
        Error, GUID, HRESULT, HSTRING, IInspectable, IInspectable_Vtbl, Interface, PCWSTR, Ref,
        Result, s, w,
    },
};

type GetSetting =
    unsafe extern "system" fn(Ref<HSTRING>, *mut Option<IInspectable>, u32) -> HRESULT;

#[repr(transparent)]
#[derive(Clone)]
struct Setting(IInspectable);

#[repr(C)]
struct SettingVtable {
    base: IInspectable_Vtbl,
    properties: [usize; 7],
    get: unsafe extern "system" fn(*mut c_void, Ref<HSTRING>, *mut Option<IInspectable>) -> HRESULT,
    set: unsafe extern "system" fn(*mut c_void, Ref<HSTRING>, *mut c_void) -> HRESULT,
}

unsafe impl Interface for Setting {
    type Vtable = SettingVtable;
    const IID: GUID = GUID::from_u128(0x40c037cc_d8bf_489e_8697_d66baa3221bf);
}

pub enum Switch {
    Energy,
    Airplane,
}

impl Switch {
    pub fn control(&self, target: Option<bool>) -> Result<bool> {
        static ENERGY: OnceLock<Result<GetSetting>> = OnceLock::new();
        static AIRPLANE: OnceLock<Result<GetSetting>> = OnceLock::new();
        let (entry, dll, id) = match self {
            Self::Energy => (
                &ENERGY,
                w!("SettingsHandlers_OneCore_BatterySaver.dll"),
                "SystemSettings_PowerAndBattery_EnergySaverAlwaysOn",
            ),
            Self::Airplane => (
                &AIRPLANE,
                w!("NetworkMobileSettings.dll"),
                "SystemSettings_Radio_IsAirplaneModeEnabled_SettingsApp",
            ),
        };
        let open = entry.get_or_init(|| load(dll)).clone()?;
        let mut raw = None;
        unsafe { open((&HSTRING::from(id)).into(), &mut raw, 0).ok()? };
        let item: Setting = raw.ok_or_else(Error::empty)?.cast()?;
        let key = HSTRING::from("Value");
        let read = || unsafe {
            let mut result = None;
            (item.vtable().get)(item.as_raw(), (&key).into(), &mut result).ok()?;
            result
                .ok_or_else(Error::empty)?
                .cast::<IPropertyValue>()?
                .GetBoolean()
        };
        let current = read()?;
        let Some(on) = target.filter(|&on| on != current) else {
            return Ok(current);
        };
        let value = PropertyValue::CreateBoolean(on)?;
        unsafe { (item.vtable().set)(item.as_raw(), (&key).into(), value.as_raw()).ok()? };
        let start = Instant::now();
        while read()? != on {
            if start.elapsed() >= Duration::from_secs(2) {
                return Err(Error::new(HRESULT(0x800705b4u32 as i32), "系统未确认切换"));
            }
            thread::sleep(Duration::from_millis(15));
        }
        Ok(on)
    }
}

fn load(dll: PCWSTR) -> Result<GetSetting> {
    // Keep the System32 module loaded while its COM objects and entry point are in use.
    unsafe {
        let module = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let proc = GetProcAddress(module, s!("GetSetting")).ok_or_else(Error::from_win32)?;
        Ok(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            GetSetting,
        >(proc))
    }
}
