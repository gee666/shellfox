//! Where each WSL distribution of this Windows user keeps its disk, so the
//! resource guard can check free space on the drive that holds its ext4.vhdx.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        RRF_RT_REG_SZ,
    },
};

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
/// Far more distributions than one user registers; the loop stops early.
const MAX_DISTRIBUTIONS: u32 = 1024;
/// Characters in a value, terminator included.
const MAX_VALUE: usize = 32 * 1024;

/// `(DistributionName, BasePath)` from each `HKCU\...\Lxss\{guid}` key. A key
/// without both values is skipped; a missing Lxss key gives an empty list.
pub fn distribution_base_paths() -> Vec<(String, PathBuf)> {
    let mut lxss: HKEY = ptr::null_mut();
    let path = crate::windows::wide(LXSS);
    // SAFETY: a NUL-terminated key path and an owned output handle.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut lxss) }
        != ERROR_SUCCESS
    {
        return Vec::new();
    }
    let mut distributions = Vec::new();
    for index in 0..MAX_DISTRIBUTIONS {
        // Registry key names are at most 255 characters.
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        // SAFETY: `name` holds `length` characters; optional outputs are null.
        let status = unsafe {
            RegEnumKeyExW(
                lxss,
                index,
                name.as_mut_ptr(),
                &mut length,
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        let key = &name[..length as usize + 1];
        let (Some(distro), Some(base)) = (
            value(lxss, key, "DistributionName"),
            value(lxss, key, "BasePath"),
        ) else {
            continue;
        };
        let Ok(distro) = distro.into_string() else {
            continue;
        };
        let base = PathBuf::from(base);
        let base = match base.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
            Some(plain) => PathBuf::from(plain),
            None => base,
        };
        distributions.push((distro, base));
    }
    // SAFETY: closes the key opened above exactly once.
    unsafe { RegCloseKey(lxss) };
    distributions
}

/// A REG_SZ value of the NUL-terminated subkey `key`.
fn value(parent: HKEY, key: &[u16], name: &str) -> Option<OsString> {
    let name = crate::windows::wide(name);
    let mut data = vec![0u16; MAX_VALUE];
    let mut bytes = (data.len() * 2) as u32;
    // SAFETY: `data` holds `bytes` bytes; RRF_RT_REG_SZ NUL-terminates it.
    let status = unsafe {
        RegGetValueW(
            parent,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let text = &data[..bytes as usize / 2];
    let text = text.strip_suffix(&[0]).unwrap_or(text);
    (!text.is_empty()).then(|| OsString::from_wide(text))
}

#[cfg(test)]
mod tests {
    #[test]
    fn registered_distributions_have_absolute_base_paths() {
        for (name, base) in super::distribution_base_paths() {
            assert!(!name.is_empty());
            assert!(base.is_absolute(), "{}", base.display());
            assert!(!base.as_os_str().to_string_lossy().starts_with(r"\\?\"));
        }
    }
}
