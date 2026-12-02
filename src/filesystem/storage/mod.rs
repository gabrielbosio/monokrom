#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod wasm;

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;
#[cfg(target_arch = "wasm32")]
pub use wasm::*;

pub const SAVE_FILE: &str = ".save";

#[cfg(test)]
pub(crate) static SAVE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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

    // No path separators
    if filename.contains('/') || filename.contains('\\') {
        return false;
    }

    // No special names
    if filename == "." || filename == ".." {
        return false;
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{bytes_to_hex, hex_to_bytes};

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
}
