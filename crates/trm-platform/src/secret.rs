//! Entschlüsselt, was die Electron-Version unter Windows mit DPAPI abgelegt hat.

/// DPAPI für das angemeldete Windows-Konto. Auf anderen Systemen `None`.
#[cfg(windows)]
pub fn dpapi(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    call(data, |i, o| {
        // SAFETY: Beide Zeiger stammen aus `call` und sind gültig; alle weggelassenen Angaben dürfen laut Windows-API null sein.
        #[allow(unsafe_code)]
        unsafe {
            CryptUnprotectData(
                i as *const CRYPT_INTEGER_BLOB,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                o,
            )
        }
    })
}
#[cfg(not(windows))]
pub fn dpapi(_: &[u8]) -> Option<Vec<u8>> {
    None
}

/// Gegenstück zu [`dpapi`], damit sich die Übernahme mit echten Daten testen lässt.
#[cfg(windows)]
pub fn dpapi_protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    call(data, |i, o| {
        // SAFETY: wie in `dpapi`.
        #[allow(unsafe_code)]
        unsafe {
            CryptProtectData(
                i as *const CRYPT_INTEGER_BLOB,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                o,
            )
        }
    })
}
#[cfg(not(windows))]
pub fn dpapi_protect(_: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
type Blob = windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB;

#[cfg(windows)]
fn call(data: &[u8], f: impl FnOnce(&Blob, &mut Blob) -> i32) -> Option<Vec<u8>> {
    let input = Blob {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = Blob {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    if f(&input, &mut out) == 0 || out.pbData.is_null() {
        return None;
    }
    // SAFETY: Bei Erfolg zeigt `out` auf `cbData` Bytes, die Windows angelegt hat. Sie werden genau einmal kopiert und danach freigegeben.
    #[allow(unsafe_code)]
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        windows_sys::Win32::Foundation::LocalFree(out.pbData.cast());
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let back = dpapi_protect("geheim ä".as_bytes()).map(|c| dpapi(&c));
        if cfg!(windows) {
            assert_eq!(back, Some(Some("geheim ä".as_bytes().to_vec())));
            assert_eq!(dpapi(b"kein DPAPI"), None);
        } else {
            assert_eq!(back, None);
        }
    }
}
