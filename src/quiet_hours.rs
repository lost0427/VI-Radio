use std::ffi::c_void;
use windows::{
    Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree},
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, w},
};

// The shell exposes the user-selected notification profile on this IUnknown interface.
#[repr(transparent)]
#[derive(Clone)]
struct QuietHours(IUnknown);
#[repr(C)]
struct QuietHoursVtable {
    base: IUnknown_Vtbl,
    get_profile: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    set_profile: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}
unsafe impl Interface for QuietHours {
    type Vtable = QuietHoursVtable;
    const IID: GUID = GUID::from_u128(0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f);
}

pub fn control(target: Option<bool>) -> windows::core::Result<bool> {
    const CLSID: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
    let service: QuietHours = unsafe { CoCreateInstance(&CLSID, None, CLSCTX_LOCAL_SERVER)? };
    let off = w!("Microsoft.QuietHoursProfile.Unrestricted");
    unsafe {
        if let Some(on) = target {
            let profile = if on {
                w!("Microsoft.QuietHoursProfile.PriorityOnly")
            } else {
                off
            };
            (service.vtable().set_profile)(service.as_raw(), profile).ok()?;
        }
        let mut selected = PWSTR::null();
        (service.vtable().get_profile)(service.as_raw(), &mut selected).ok()?;
        let current = (!selected.is_null()).then(|| selected.as_wide() != off.as_wide());
        CoTaskMemFree(Some(selected.0.cast()));
        current
            .filter(|on| target.is_none_or(|desired| desired == *on))
            .ok_or_else(|| {
                windows::core::Error::new(
                    windows::core::HRESULT(0x80004005u32 as i32),
                    "系统未确认勿扰设置",
                )
            })
    }
}
