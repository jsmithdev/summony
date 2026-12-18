//! Decode recoll's `file://` URL output (C4).

use std::path::PathBuf;

pub(super) fn recoll_file_url(line: &str) -> Option<PathBuf> {
    let url_path = line.trim().strip_prefix("file://")?;
    let path = if url_path.starts_with('/') {
        url_path
    } else {
        url_path.strip_prefix("localhost/")?
    };
    let mut decoded = Vec::with_capacity(path.len());
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(decoded).ok()?))
}
