use std::io;
use std::path::PathBuf;

#[cfg(target_os = "android")]
mod android;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod native;
#[cfg(target_arch = "wasm32")]
mod wasm;

#[cfg(target_os = "android")]
pub use android::*;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub use native::*;
#[cfg(target_arch = "wasm32")]
pub use wasm::*;

#[cfg(test)]
pub(crate) static SAVE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug)]
pub struct SaveLocation {
    pub id: String,
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub directory: PathBuf,
}

impl SaveLocation {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    pub fn new(id: impl Into<String>, directory: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            directory: directory.into(),
        }
    }

    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    pub fn new(id: impl Into<String>, _directory: impl Into<PathBuf>) -> Self {
        Self { id: id.into() }
    }
}

pub(crate) fn encode_save_id(id: &str) -> String {
    let mut out = String::new();
    for &byte in id.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn wasm_save_key(id: &str) -> std::io::Result<String> {
    if id.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty save identity",
        ));
    }
    Ok(format!("monokrom:save:{}", encode_save_id(id)))
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, ()> {
    fn digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let high = digit(pair[0]).ok_or(())?;
        let low = digit(pair[1]).ok_or(())?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

/// Validate filename (no path separators, not empty, reasonable length)
pub fn is_valid_filename(filename: &str) -> bool {
    if filename.is_empty() {
        return false;
    }

    if filename.len() > 255 {
        return false;
    }

    // No path separators or drive prefixes
    if filename.contains('/')
        || filename.contains('\\')
        || filename.contains(':')
        || filename.contains('\0')
    {
        return false;
    }

    // No special names
    if filename == "." || filename == ".." {
        return false;
    }

    true
}

pub fn is_mkr_filename(filename: &str) -> bool {
    filename.ends_with(".mkr")
}

pub fn normalize_mkr_filename(name: &str) -> String {
    if is_mkr_filename(name) {
        name.to_string()
    } else {
        format!("{name}.mkr")
    }
}

pub fn is_valid_project_filename(filename: &str) -> bool {
    is_valid_filename(filename) && is_mkr_filename(filename)
}

pub fn normalize_project_filename(name: &str) -> Option<String> {
    if !is_valid_filename(name) {
        return None;
    }
    let normalized = normalize_mkr_filename(name);
    if is_valid_project_filename(&normalized) {
        Some(normalized)
    } else {
        None
    }
}

pub(crate) fn validate_project_filename(filename: &str) -> io::Result<()> {
    if is_valid_project_filename(filename) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid project filename",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bytes_to_hex, encode_save_id, hex_to_bytes, is_valid_project_filename,
        normalize_mkr_filename, normalize_project_filename, wasm_save_key,
    };

    #[test]
    fn hex_roundtrip() {
        let data = [0x00, 0x01, 0x7F, 0x80, 0xAB, 0xFF];
        assert_eq!(bytes_to_hex(&data), "00017f80abff");
        assert_eq!(hex_to_bytes("00017f80abff").unwrap(), data);
        assert_eq!(hex_to_bytes("00017F80ABFF").unwrap(), data);
    }

    #[test]
    fn hex_rejects_invalid_input() {
        assert!(hex_to_bytes("0").is_err());
        assert!(hex_to_bytes("zz").is_err());
        assert!(hex_to_bytes("0g").is_err());
    }

    #[test]
    fn save_id_encoding_is_safe_and_distinct() {
        assert_eq!(encode_save_id("mygame"), "mygame");
        assert_eq!(encode_save_id("my game.mkr"), "my%20game.mkr");
        assert_eq!(encode_save_id("../x"), "..%2Fx");
        assert_eq!(encode_save_id("a%20b"), "a%2520b");
    }

    #[test]
    fn wasm_save_key_uses_dedicated_namespace() {
        assert_eq!(wasm_save_key("mygame").unwrap(), "monokrom:save:mygame");
        assert!(wasm_save_key("").is_err());
    }

    #[test]
    fn project_filenames_normalize_to_mkr() {
        assert_eq!(normalize_mkr_filename("game"), "game.mkr");
        assert_eq!(normalize_mkr_filename("game.mkr"), "game.mkr");
        assert_eq!(normalize_mkr_filename("game.v2"), "game.v2.mkr");
        assert_eq!(normalize_mkr_filename("game.mkr.mkr"), "game.mkr.mkr");

        assert_eq!(normalize_project_filename("game").unwrap(), "game.mkr");
        assert_eq!(
            normalize_project_filename("game.v2").unwrap(),
            "game.v2.mkr"
        );
        assert!(normalize_project_filename("~/game.mkr").is_none());
        assert!(normalize_project_filename("../game").is_none());
        assert!(normalize_project_filename("").is_none());
        assert!(is_valid_project_filename("game.mkr"));
        assert!(!is_valid_project_filename("game"));
        assert!(!is_valid_project_filename("game.mkr.txt"));
    }
}
