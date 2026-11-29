use std::{ffi::CString, ptr};
use windows_sys::Win32::{Security::Cryptography::*, System::Registry::*};

/// Ask the user's installed CryptoAPI provider to verify the publisher's
/// registry record. Never initialize a missing key container or export a key.
pub(super) fn status(name: &[u8]) -> i32 {
    let Ok(name) = CString::new(name) else {
        return 2;
    };
    let mut data = [0u8; 200];
    let mut len = data.len() as u32;
    let mut registry = ptr::null_mut();
    unsafe {
        if RegOpenKeyExA(
            HKEY_CURRENT_USER,
            c"SoftWare\\DigimarketTools\\LicenseCheck".as_ptr().cast(),
            0,
            KEY_QUERY_VALUE,
            &mut registry,
        ) != 0
        {
            return 1;
        }
        let query = RegQueryValueExA(
            registry,
            name.as_ptr().cast(),
            ptr::null(),
            ptr::null_mut(),
            data.as_mut_ptr(),
            &mut len,
        );
        RegCloseKey(registry);
        if query != 0 {
            return 2;
        }
        let mut provider = 0;
        if CryptAcquireContextA(
            &mut provider,
            name.as_ptr().cast(),
            c"Microsoft Enhanced Cryptographic Provider v1.0"
                .as_ptr()
                .cast(),
            PROV_RSA_FULL,
            CRYPT_MACHINE_KEYSET,
        ) == 0
        {
            return 3;
        }
        let mut key = 0;
        let status = if CryptGetUserKey(provider, AT_KEYEXCHANGE, &mut key) == 0 {
            4
        } else {
            let decrypted = CryptDecrypt(key, 0, 1, 0, data.as_mut_ptr(), &mut len);
            CryptDestroyKey(key);
            if decrypted == 0 {
                5
            } else {
                let record = data.get(..len as usize).unwrap_or_default();
                let mismatches = b"LICENSENO:"
                    .iter()
                    .enumerate()
                    .filter(|(i, b)| record.get(*i) != Some(*b))
                    .count() as i32;
                if mismatches == 0 {
                    0
                } else {
                    10 + mismatches
                }
            }
        };
        CryptReleaseContext(provider, 0);
        status
    }
}
