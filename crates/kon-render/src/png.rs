//! Minimal PNG encoder for `Gray8` frames.
//!
//! The encoder uses stored (uncompressed) DEFLATE blocks, so it needs no
//! compression dependency and produces byte-for-byte deterministic files.
//! PNG is the interchange format for screenshots and automated visual checks;
//! PGM remains the smaller, simpler on-disk dump.
//!
//! shortcut: stored DEFLATE blocks only, add zlib compression when screenshot
//! size or transfer time starts to matter.

use std::fs;
use std::io;
use std::path::Path;

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MAX_STORED_BLOCK: usize = 65_535;

/// Encodes an 8-bit grayscale image as PNG.
///
/// Returns an error instead of panicking when the dimensions are zero or
/// the pixel slice does not hold exactly `width * height` bytes.
pub fn encode_png(width: u32, height: u32, pixels: &[u8]) -> io::Result<Vec<u8>> {
    if width == 0 || height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PNG dimensions must be non-zero",
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "PNG size overflow"))?;
    if pixels.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PNG pixel count must equal width * height",
        ));
    }

    let mut out = Vec::with_capacity(pixels.len() + pixels.len() / 1024 + 256);
    out.extend_from_slice(&SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 0; // color type: grayscale
                 // compression, filter and interlace methods stay zero
    write_chunk(&mut out, b"IHDR", &ihdr);

    // Raw scanlines need a filter byte; filter 0 keeps the encoder trivial.
    let mut raw = Vec::with_capacity(pixels.len() + height as usize);
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / MAX_STORED_BLOCK * 5 + 6);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut blocks = raw.chunks(MAX_STORED_BLOCK).peekable();
    if blocks.peek().is_none() {
        zlib.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        let last = blocks.peek().is_none();
        zlib.push(u8::from(last));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

pub fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, encode_png(width, height, pixels)?)
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = 0xffff_ffffu32;
    crc = crc32(crc, kind);
    crc = crc32(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xedb8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5_552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk_crc(data: &[u8], offset: usize, length: usize) -> (u32, u32) {
        let crc_at = offset + 8 + length;
        let stored = u32::from_be_bytes(data[crc_at..crc_at + 4].try_into().unwrap());
        let mut crc = 0xffff_ffffu32;
        crc = crc32(crc, &data[offset + 4..crc_at]);
        (stored, !crc)
    }

    /// Reverses the stored DEFLATE blocks used by the encoder.
    fn inflate_stored(zlib: &[u8]) -> Vec<u8> {
        assert_eq!(&zlib[..2], &[0x78, 0x01]);
        let mut out = Vec::new();
        let mut offset = 2;
        loop {
            let header = zlib[offset];
            offset += 1;
            assert_eq!(header >> 1, 0, "only stored blocks are expected");
            let len = u16::from_le_bytes([zlib[offset], zlib[offset + 1]]) as usize;
            let nlen = u16::from_le_bytes([zlib[offset + 2], zlib[offset + 3]]);
            assert_eq!(nlen, !(len as u16));
            offset += 4;
            out.extend_from_slice(&zlib[offset..offset + len]);
            offset += len;
            if header & 1 == 1 {
                break;
            }
        }
        out
    }

    #[test]
    fn png_has_valid_signature_ihdr_and_crcs() {
        let png = encode_png(2, 2, &[0, 64, 128, 255]).unwrap();
        assert_eq!(&png[..8], &SIGNATURE);

        let ihdr_len = u32::from_be_bytes(png[8..12].try_into().unwrap()) as usize;
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(ihdr_len, 13);
        let (stored, computed) = chunk_crc(&png, 8, 13);
        assert_eq!(stored, computed);
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 2);
        assert_eq!(png[24], 8);
        assert_eq!(png[25], 0);
        assert_eq!(
            &png[png.len() - 12..],
            &[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]
        );
    }

    #[test]
    fn pixels_round_trip_through_the_stored_deflate_stream() {
        let pixels: Vec<u8> = (0..12).collect();
        let png = encode_png(4, 3, &pixels).unwrap();
        let idat = png
            .windows(4)
            .position(|window| window == b"IDAT")
            .expect("IDAT chunk");
        let len = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
        let payload = &png[idat + 4..idat + 4 + len];
        let raw = inflate_stored(payload);

        assert_eq!(raw.len(), (4 + 1) * 3);
        assert!(raw.chunks(5).all(|row| row[0] == 0));
        let decoded: Vec<u8> = raw.chunks(5).flat_map(|row| row[1..].to_vec()).collect();
        assert_eq!(decoded, pixels);
    }

    #[test]
    fn large_images_use_multiple_blocks() {
        let pixels = vec![7u8; 70_000 * 2];
        let png = encode_png(70_000, 2, &pixels).unwrap();
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
        let len = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
        let raw = inflate_stored(&png[idat + 4..idat + 4 + len]);
        assert_eq!(raw.len(), 70_001 * 2);
    }

    #[test]
    fn write_png_creates_parent_directories() {
        let dir = std::env::temp_dir().join(format!(
            "kon-render-png-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = dir.join("nested").join("frame.png");
        write_png(&path, 1, 1, &[42]).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], &SIGNATURE);
        fs::remove_dir_all(dir).unwrap();
    }
}
