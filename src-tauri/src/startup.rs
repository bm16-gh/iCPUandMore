//! Starting with Windows, through the current user's Run list in the registry.

use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager records that the user switched a startup program off. An odd first byte means off.
const SWITCHED_OFF: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// A test run must not touch the real entry.
fn entry() -> &'static str {
    if crate::store::test_folder().is_some() { "iCPU and More test" } else { "iCPU and More" }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn get(key: &str, name: &str, kind: u32) -> Option<Vec<u8>> {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = vec![0u8; 4096];
    let mut n = bytes.len() as u32;
    // SAFETY: both names end in a zero, and `n` is the room in `bytes`.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, null_mut(), bytes.as_mut_ptr().cast(), &mut n) };
    bytes.truncate(n as usize);
    (r == ERROR_SUCCESS).then_some(bytes)
}

fn remove(key: &str, name: &str) -> bool {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both names end in a zero.
    matches!(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND)
}

fn command(name: &str) -> Option<String> {
    let b = get(RUN, name, RRF_RT_REG_SZ)?;
    let text: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&text).trim_end_matches('\0').to_owned())
}

fn is_on(name: &str) -> bool {
    command(name).is_some() && get(SWITCHED_OFF, name, RRF_RT_REG_BINARY).is_none_or(|b| b.first().is_none_or(|b| b % 2 == 0))
}

fn add(name: &str, program: &Path) -> bool {
    // The quotes matter, because the folder's name has spaces.
    let text = wide(&format!("\"{}\"", program.display()));
    let (key, value) = (wide(RUN), wide(name));
    // SAFETY: both names and the text end in a zero, and the size is the text's own in bytes.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, text.as_ptr().cast(), text.len() as u32 * 2) == ERROR_SUCCESS }
}

pub fn on() -> bool {
    is_on(entry())
}

pub fn set(on: bool) -> Result<(), String> {
    let done = if on {
        std::env::current_exe().is_ok_and(|exe| add(entry(), &exe)) && remove(SWITCHED_OFF, entry())
    } else {
        remove(RUN, entry())
    };
    if done { Ok(()) } else { Err("Windows didn’t allow that change.".into()) }
}

/// Installing over an older version removes that one first, and its startup entry with it. A program that was moved leaves an
/// entry that points nowhere. Either way the user asked for it, so put it back. One switched off in Task Manager stays off.
pub fn restore(wanted: bool) {
    let works = command(entry()).is_some_and(|c| Path::new(c.trim_matches('"')).exists());
    if let (true, false, Ok(exe)) = (wanted, works, std::env::current_exe()) {
        add(entry(), &exe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_can_be_added_switched_off_and_removed() {
        let name = format!("iCPU and More test {}", std::process::id());
        assert!(!is_on(&name));
        assert!(add(&name, Path::new(r"Some Folder\a.exe")) && is_on(&name));
        assert_eq!(command(&name).as_deref(), Some(r#""Some Folder\a.exe""#));
        // What Task Manager writes.
        let (key, value, off) = (wide(SWITCHED_OFF), wide(&name), [3u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        // SAFETY: both names end in a zero, and 12 is the size of `off`.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_BINARY, off.as_ptr().cast(), 12) };
        assert!(!is_on(&name));
        assert!(remove(SWITCHED_OFF, &name) && is_on(&name));
        assert!(remove(RUN, &name) && !is_on(&name));
        assert!(remove(RUN, &name), "removing one that isn't there is fine");
    }
}
