//! The window's own handle on SMTC's display updater, for the clear souvlaki has no call for.

use std::ffi::c_void;

use windows::Media::{
    MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsDisplayUpdater,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;

pub(super) struct SmtcDisplay(SystemMediaTransportControlsDisplayUpdater);

impl SmtcDisplay {
    /// The display of the controls SMTC keeps for `hwnd`, the ones souvlaki attaches to.
    #[allow(
        unsafe_code,
        reason = "FFI to ISystemMediaTransportControlsInterop::GetForWindow, the call souvlaki makes itself, on the shown window's HWND."
    )]
    pub(super) fn for_window(hwnd: *mut c_void) -> windows::core::Result<Self> {
        let interop = windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >()?;
        // SAFETY: `hwnd` names the live window, read off winit by `ui::window_chrome::win32_hwnd`
        // on the event loop that owns it, and the generic types the result by the IID it passes.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(HWND(hwnd))? };
        Ok(Self(controls.DisplayUpdater()?))
    }

    /// Blanks the panel. `ClearAll` unsets the type too, which souvlaki sets only at attach, and
    /// each metadata update of souvlaki's reads `MusicProperties`, which an unset type refuses.
    pub(super) fn clear(&self) -> windows::core::Result<()> {
        self.0.ClearAll()?;
        self.0.SetType(MediaPlaybackType::Music)?;
        self.0.Update()
    }
}
