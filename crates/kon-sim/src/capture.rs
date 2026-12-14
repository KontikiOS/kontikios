//! Binary Netpbm screenshots of the panel framebuffer.

use std::fs;
use std::io;
use std::path::Path;

/// Encodes an 8-bit grayscale image as a binary PGM (`P5`).
pub fn encode_pgm(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let expected = width as usize * height as usize;
    assert_eq!(
        pixels.len(),
        expected,
        "PGM pixel count must equal width * height"
    );

    let header = format!("P5\n{width} {height}\n255\n");
    let mut out = Vec::with_capacity(header.len() + pixels.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(pixels);
    out
}

pub fn write_pgm(path: &Path, width: u32, height: u32, pixels: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, encode_pgm(width, height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pgm_header_and_payload_are_correct() {
        let data = [0u8, 64, 128, 255];
        let encoded = encode_pgm(2, 2, &data);
        let header = b"P5\n2 2\n255\n";
        assert_eq!(&encoded[..header.len()], header);
        assert_eq!(&encoded[header.len()..], &data);
    }

    #[test]
    fn write_pgm_creates_parent_directories() {
        let dir = std::env::temp_dir().join(format!(
            "kon-sim-capture-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = dir.join("nested").join("frame.pgm");
        write_pgm(&path, 1, 1, &[7]).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"P5\n1 1\n255\n\x07");
        fs::remove_dir_all(dir).unwrap();
    }
}
