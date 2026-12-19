//! The current user's registry hive, for the Windows settings that have no API of their own.

use std::io;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

/// Large enough that a typical value read here takes one call.
const FIRST_READ_SIZE: usize = 256;

/// The `REG_DWORD` at `sub_key` / `name` under `HKEY_CURRENT_USER`, `None` where it is missing or
/// of another type.
pub(super) fn read_user_dword(sub_key: &str, name: &str) -> Option<u32> {
    let bytes = read_user_value(sub_key, name, RRF_RT_REG_DWORD)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// The `REG_SZ` at `sub_key` / `name`, `None` where it is missing, of another type or not UTF-16.
pub(super) fn read_user_string(sub_key: &str, name: &str) -> Option<String> {
    let bytes = read_user_value(sub_key, name, RRF_RT_REG_SZ)?;
    let units = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair));
    char::decode_utf16(units.take_while(|&unit| unit != 0)).collect::<Result<_, _>>().ok()
}

/// The `REG_BINARY` at `sub_key` / `name`, `None` where it is missing or of another type.
pub(super) fn read_user_binary(sub_key: &str, name: &str) -> Option<Vec<u8>> {
    read_user_value(sub_key, name, RRF_RT_REG_BINARY)
}

/// `kind`'s `RRF_RT_*` makes a value of any other type fail the read. Retried at the size the hive
/// reports, a value being free to grow between two calls.
#[allow(
    unsafe_code,
    reason = "FFI to RegGetValueW. The data pointer targets a live Vec whose length is the size handed in `pcbData`, which the API never writes past, and both name pointers are NUL-terminated buffers built here."
)]
fn read_user_value(sub_key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let sub_key = nul_terminated_wide(sub_key);
    let name = nul_terminated_wide(name);
    let mut data = vec![0_u8; FIRST_READ_SIZE];
    loop {
        let mut size = u32::try_from(data.len()).ok()?;
        // SAFETY: `sub_key` and `name` are NUL-terminated UTF-16 buffers that outlive the call.
        // `data` is a live allocation of exactly the `size` bytes handed in, and the API answers
        // `ERROR_MORE_DATA` rather than write past them. The type out-parameter may be null, and the
        // API retains no pointer.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub_key.as_ptr(),
                name.as_ptr(),
                kind,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                std::ptr::from_mut::<u32>(&mut size),
            )
        };
        let size = usize::try_from(size).ok()?;
        match status {
            ERROR_SUCCESS => {
                data.truncate(size);
                return Some(data);
            }
            ERROR_MORE_DATA if size > data.len() => data.resize(size, 0),
            _ => return None,
        }
    }
}

/// Writes `value` as the `REG_SZ` at `sub_key` / `name`, creating the key where it is missing.
#[allow(
    unsafe_code,
    reason = "FFI to RegSetKeyValueW. The data pointer targets a live Vec whose byte length is the one handed in `cbData`, and both name pointers are NUL-terminated buffers built here."
)]
pub(super) fn set_user_string(sub_key: &str, name: &str, value: &str) -> io::Result<()> {
    let sub_key = nul_terminated_wide(sub_key);
    let name = nul_terminated_wide(name);
    // `REG_SZ`'s size counts the terminating NUL.
    let data = nul_terminated_wide(value);
    let size = u32::try_from(size_of_val(data.as_slice())).map_err(io::Error::other)?;

    // SAFETY: `sub_key`, `name` and `data` are NUL-terminated UTF-16 buffers that outlive the call,
    // and `size` is `data`'s exact length in bytes. The API copies the data and retains no pointer.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            sub_key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            size,
        )
    };
    win32_result(status)
}

/// Deletes the value at `sub_key` / `name`, one already absent counting as deleted.
#[allow(
    unsafe_code,
    reason = "FFI to RegDeleteKeyValueW. Both name pointers are NUL-terminated buffers built here."
)]
pub(super) fn delete_user_value(sub_key: &str, name: &str) -> io::Result<()> {
    let sub_key = nul_terminated_wide(sub_key);
    let name = nul_terminated_wide(name);

    // SAFETY: `sub_key` and `name` are NUL-terminated UTF-16 buffers that outlive the call, and the
    // API retains neither.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, sub_key.as_ptr(), name.as_ptr()) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    win32_result(status)
}

fn win32_result(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(status.cast_signed()))
}

fn nul_terminated_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
#[path = "tests/registry_tests.rs"]
mod tests;
