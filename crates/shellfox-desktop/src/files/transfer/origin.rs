//! Marks a finished download as coming from another computer, so Windows
//! (SmartScreen, Office Protected View) and macOS (Gatekeeper) treat it as
//! downloaded. Linux has no common equivalent.
use std::path::Path;

pub(super) fn mark(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Zone 3 is the Internet zone.
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n")
    }
    #[cfg(target_os = "macos")]
    {
        use std::{
            ffi::{CString, c_char, c_int, c_void},
            os::unix::ffi::OsStrExt,
            time::{SystemTime, UNIX_EPOCH},
        };
        unsafe extern "C" {
            fn setxattr(
                path: *const c_char,
                name: *const c_char,
                value: *const c_void,
                size: usize,
                position: u32,
                options: c_int,
            ) -> c_int;
        }
        const XATTR_NOFOLLOW: c_int = 0x0001;
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let value = quarantine(seconds);
        let path = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: both strings are NUL-terminated and the value buffer outlives the call.
        let result = unsafe {
            setxattr(
                path.as_ptr(),
                c"com.apple.quarantine".as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                XATTR_NOFOLLOW,
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        Ok(())
    }
}

/// Flags 0083: downloaded, unverified, user approval required.
#[cfg(any(target_os = "macos", test))]
fn quarantine(seconds: u64) -> String {
    format!("0083;{seconds:x};Shellfox;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats_the_macos_quarantine_value() {
        assert_eq!(super::quarantine(0x6650_0000), "0083;66500000;Shellfox;");
    }

    #[cfg(windows)]
    #[test]
    fn writes_the_windows_zone_identifier() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("download.bin");
        std::fs::write(&file, b"data").unwrap();
        super::mark(&file).unwrap();
        let mut stream = file.into_os_string();
        stream.push(":Zone.Identifier");
        assert_eq!(
            std::fs::read_to_string(stream).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\n"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sets_the_macos_quarantine_attribute() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("download.bin");
        std::fs::write(&file, b"data").unwrap();
        super::mark(&file).unwrap();
        let output = shellfox_test_support::hidden_command("xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).starts_with("0083;"));
    }
}
