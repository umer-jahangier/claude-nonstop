//! Unlocks the vault's key the way PowerShell does it for the gateway, only without starting
//! PowerShell, which takes a second. It leaves this program only through the gateway's standard
//! input (gate::door).

use notch_core::json::Json;
use windows::core::PWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

/// None when the key is kept somewhere else, or can't be unlocked. The gateway then does it.
pub fn key() -> Option<String> {
    let home = gate::home();
    let kept = Json::parse(&std::fs::read_to_string(home.join("keystore.json")).ok()?)?;
    if kept.get("backend").text() != Some("dpapi") {
        return None;
    }
    unlock(&base64(std::fs::read_to_string(home.join("master.dpapi")).ok()?.trim())?)
}

fn unlock(locked: &[u8]) -> Option<String> {
    let from = CRYPT_INTEGER_BLOB { cbData: locked.len() as u32, pbData: locked.as_ptr() as *mut u8 };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&from, None::<*mut PWSTR>, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        let open = std::slice::from_raw_parts_mut(to.pbData, to.cbData as usize);
        let key = String::from_utf8(open.to_vec()).ok();
        open.fill(0);
        let _ = LocalFree(Some(HLOCAL(to.pbData.cast())));
        key
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut have) = (0u32, 0);
    for b in text.bytes().take_while(|b| *b != b'=') {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Cryptography::CryptProtectData;

    #[test]
    fn unlocks_what_windows_locked() {
        assert_eq!(base64("aGVsbG8gdGhlcmU=").unwrap(), b"hello there");
        assert!(base64("a*b").is_none());
        let key = b"00ff".repeat(16);
        let from = CRYPT_INTEGER_BLOB { cbData: key.len() as u32, pbData: key.as_ptr() as *mut u8 };
        let mut to = CRYPT_INTEGER_BLOB::default();
        let locked = unsafe {
            CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).unwrap();
            std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec()
        };
        assert_eq!(unlock(&locked).unwrap().as_bytes(), key);
        assert!(unlock(b"nonsense").is_none());
    }
}
