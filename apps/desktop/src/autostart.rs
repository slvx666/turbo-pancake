//! "Запускать вместе с Windows" (FEATURES_PLAN 6.2): a value under the user's
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` key starts the app hidden in the
//! notification area (`--background`). Per user, no administrator rights; the setting
//! shown is always read back from the registry.

/// The Run value name.
pub const VALUE: &str = "turbo-pancake";
/// The argument the autostart entry passes: start in the tray without a window.
pub const BACKGROUND_ARG: &str = "--background";

/// The command line written to the Run key for `exe`.
pub fn command_line(exe: &std::path::Path) -> String {
    format!("\"{}\" {BACKGROUND_ARG}", exe.display())
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, w};

    const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

    fn open(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Option<HKEY> {
        let mut key = HKEY::default();
        // SAFETY: valid key handle out-pointer and NUL-terminated path.
        let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut key) };
        (r == ERROR_SUCCESS).then_some(key)
    }

    /// The command line registered now, if any.
    pub fn registered() -> Option<String> {
        let key = open(KEY_QUERY_VALUE)?;
        let name = HSTRING::from(super::VALUE);
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length are valid for the call.
        let r = unsafe {
            RegQueryValueExW(
                key,
                &name,
                None,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        // SAFETY: the key was opened above.
        unsafe {
            let _ = RegCloseKey(key);
        }
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        Some(s.trim_end_matches('\0').to_owned())
    }

    pub fn set(on: bool) -> Result<(), String> {
        let key = open(KEY_SET_VALUE).ok_or("cannot open the Run key")?;
        let name = HSTRING::from(super::VALUE);
        let result = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value: Vec<u16> = super::command_line(&exe)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `value` is a NUL-terminated UTF-16 string of the given byte length.
            let bytes =
                unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2) };
            // SAFETY: valid key, name and data.
            unsafe { RegSetValueExW(key, &name, None, REG_SZ, Some(bytes)) }
        } else {
            // SAFETY: valid key and name.
            let r = unsafe { RegDeleteValueW(key, &name) };
            if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                ERROR_SUCCESS
            } else {
                r
            }
        };
        // SAFETY: the key was opened above.
        unsafe {
            let _ = RegCloseKey(key);
        }
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry error {}", result.0))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn registered() -> Option<String> {
        None
    }
    pub fn set(_on: bool) -> Result<(), String> {
        Err("autostart is Windows-only for now".into())
    }
}

/// Whether the app starts with Windows (for this executable or another copy).
pub fn enabled() -> bool {
    imp::registered().is_some()
}

pub fn set(on: bool) -> Result<(), String> {
    imp::set(on)
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_line_quotes_the_path() {
        assert_eq!(
            super::command_line(std::path::Path::new(r"C:\Apps\tp\turbo-pancake.exe")),
            r#""C:\Apps\tp\turbo-pancake.exe" --background"#
        );
    }
}
