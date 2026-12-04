use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Result;

pub struct Apartment;

impl Apartment {
    pub fn enter() -> Result<Self> {
        // Cached WinRT factories must outlive the short-lived sampler and playback threads.
        static MTA: std::sync::OnceLock<windows::core::Result<()>> = std::sync::OnceLock::new();
        MTA.get_or_init(|| unsafe {
            windows::Win32::System::Com::CoIncrementMTAUsage().map(|_| ())
        })
        .clone()?;
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}
