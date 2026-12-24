pub fn append_section(content: &mut String, marker: &str, bytes: &[u8]) {
    if bytes.iter().all(|&byte| byte == 0) {
        return;
    }
    content.push('\n');
    content.push_str(marker);
    content.push('\n');
    for chunk in bytes.chunks(16) {
        for byte in chunk {
            content.push_str(&format!("{byte:02x}"));
        }
        content.push('\n');
    }
}

pub fn parse_section(hex: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in hex.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut i = 0;
        while i + 1 < line.len() {
            if let Ok(byte) = u8::from_str_radix(&line[i..i + 2], 16) {
                bytes.push(byte);
            }
            i += 2;
        }
    }
    bytes
}

pub fn parse_section_into(hex: &str, buf: &mut [u8]) {
    let bytes = parse_section(hex);
    let len = bytes.len().min(buf.len());
    buf[..len].copy_from_slice(&bytes[..len]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_roundtrip() {
        let bytes: Vec<u8> = (0..40).collect();
        let mut content = String::from("source");
        append_section(&mut content, "__spr__", &bytes);
        assert!(content.starts_with("source\n__spr__\n"));

        let body = content.strip_prefix("source\n__spr__\n").unwrap();
        assert_eq!(parse_section(body), bytes);

        let mut buf = [0u8; 48];
        parse_section_into(body, &mut buf);
        assert_eq!(&buf[..bytes.len()], bytes.as_slice());
        assert!(buf[bytes.len()..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn zero_section_is_skipped() {
        let mut content = String::from("source");
        append_section(&mut content, "__map__", &[0; 16]);
        assert_eq!(content, "source");
    }
}
