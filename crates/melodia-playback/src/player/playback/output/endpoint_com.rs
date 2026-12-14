//! An endpoint's own COM interfaces, reached by its id: `wasapi` wraps neither its volume control
//! nor its device topology, and keeps its `IMMDevice` to itself. Each caller has entered COM on its
//! own thread, the claim on `wasapi-out` and the listing in an apartment of its own.

use windows::Win32::Media::Audio::{IDeviceTopology, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{HSTRING, Interface, PWSTR};

/// The interface `T` of the endpoint `id`.
#[allow(
    unsafe_code,
    reason = "COM calls reaching an endpoint's interfaces, which wasapi doesn't expose. Made on a thread that has entered COM; the only pointer handed over is a string held across its call."
)]
pub(super) fn activate<T: Interface>(id: &str) -> windows::core::Result<T> {
    // SAFETY: the CLSID is a static the crate declares, there is no outer object, and the calling
    // thread has entered COM.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let id = HSTRING::from(id);
    // SAFETY: `id` is a NUL-terminated wide string that outlives the call, which keeps no pointer
    // to it.
    let device = unsafe { enumerator.GetDevice(&id)? };
    // SAFETY: no activation parameters are passed, and the interface comes back owned.
    unsafe { device.Activate::<T>(CLSCTX_ALL, None) }
}

/// The hardware behind the endpoint `id`, the same on whichever port it is plugged into, read where
/// its topology's one connector meets the adapter. `None` where the adapter isn't named by a device
/// interface path.
#[allow(
    unsafe_code,
    reason = "COM calls into the device topology, which wasapi doesn't wrap. Nothing is handed over."
)]
pub(super) fn hardware(id: &str) -> windows::core::Result<Option<String>> {
    let topology: IDeviceTopology = activate(id)?;
    // SAFETY: nothing is handed over, and the connector comes back owned.
    let connector = unsafe { topology.GetConnector(0)? };
    // SAFETY: nothing is handed over, and the string comes back for the caller to free.
    let adapter_side = take_string(unsafe { connector.GetConnectorIdConnectedTo()? })?;
    Ok(port_free(&adapter_side))
}

/// The adapter-side `connector`, its device interface path and pin, less the path's instance
/// segment: what tells two units of one hardware apart, which for a USB device with no serial
/// number is the port. Lowercased, since a device interface path is case-insensitive.
fn port_free(connector: &str) -> Option<String> {
    let segments: Vec<&str> = connector.split('#').collect();
    let [prefix, hardware_id, _instance, interface] = segments.as_slice() else {
        return None;
    };
    let bus = prefix.rsplit_once('\\').map_or(*prefix, |(_, bus)| bus);
    Some(format!("{bus}#{hardware_id}#{interface}").to_ascii_lowercase())
}

/// The string COM handed over, copied out and freed.
#[allow(unsafe_code, reason = "Reads and frees a string COM allocated for the caller.")]
fn take_string(raw: PWSTR) -> windows::core::Result<String> {
    // SAFETY: COM handed over a NUL-terminated string that nothing else holds.
    let copied = unsafe { raw.to_string() };
    // SAFETY: COM allocated it for the caller to free, and it is not read again.
    unsafe { CoTaskMemFree(Some(raw.0.cast_const().cast())) };
    copied.map_err(windows::core::Error::from)
}
