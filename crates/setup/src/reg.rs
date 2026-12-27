//! A few values of the registry, all of the current user.
use crate::Result;
use windows::core::HSTRING;
use windows::Win32::System::Registry::*;

pub fn text(key: &str, name: &str) -> Option<String> {
    let b = get(key, name, RRF_RT_REG_SZ)?;
    let wide: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&wide))
}
pub fn bytes(key: &str, name: &str) -> Option<Vec<u8>> {
    get(key, name, RRF_RT_REG_BINARY)
}
fn get(key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0;
    // SAFETY: the buffer is as large as the size says.
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, None, Some(&mut size)).ok().ok()?;
        let mut b = vec![0u8; size as usize];
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, kind, None, Some(b.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
        b.truncate(size as usize);
        Some(b)
    }
}
fn set(key: &str, name: &str, kind: REG_VALUE_TYPE, b: &[u8]) -> Result<()> {
    // SAFETY: the bytes live through the call.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), kind.0, Some(b.as_ptr().cast()), b.len() as u32) }
        .ok()
        .map_err(|e| format!("The registry could not be changed: {}", e.message()))
}
pub fn set_text(key: &str, name: &str, v: &str) -> Result<()> {
    set(key, name, REG_SZ, &v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>())
}
pub fn set_number(key: &str, name: &str, v: u32) -> Result<()> {
    set(key, name, REG_DWORD, &v.to_le_bytes())
}
pub fn set_bytes(key: &str, name: &str, v: &[u8]) -> Result<()> {
    set(key, name, REG_BINARY, v)
}
pub fn delete(key: &str, name: &str) {
    // SAFETY: no pointers but the names.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
}
pub fn delete_tree(key: &str) {
    // SAFETY: as above.
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
}
/// Only if there is nothing below it.
pub fn delete_empty(key: &str) {
    // SAFETY: as above.
    let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
}
