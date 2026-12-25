//! Minimal, zero-unsafe, pure-Rust ZIP writer for OOXML (`.docx`) packages.
//!
//! Uses standard ZIP STORE (method 0) with IEEE 802.3 CRC-32 and UTF-8 filename
//! flags (bit 11), which is universally supported by Microsoft Word, WPS Office,
//! LibreOffice Writer, Apple Pages, and Google Docs without external zip crates.

struct ZipEntry {
    name: String,
    crc32: u32,
    size: u32,
    offset: u32,
}

pub(super) struct ZipWriter {
    buf: Vec<u8>,
    entries: Vec<ZipEntry>,
}

impl ZipWriter {
    pub(super) fn new() -> Self {
        Self {
            buf: Vec::with_capacity(64 * 1024),
            entries: Vec::new(),
        }
    }

    pub(super) fn add_file(&mut self, name: &str, data: &[u8]) {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let offset = self.buf.len() as u32;

        // Local file header (30 bytes + filename)
        self.buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes()); // signature
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // flags: UTF-8 filename
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // compression method: STORE
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        self.buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date (2022-01-01)
        self.buf.extend_from_slice(&crc.to_le_bytes()); // crc-32
        self.buf.extend_from_slice(&size.to_le_bytes()); // compressed size
        self.buf.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        self.buf
            .extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        self.buf.extend_from_slice(name_bytes);
        self.buf.extend_from_slice(data);

        self.entries.push(ZipEntry {
            name: name.to_owned(),
            crc32: crc,
            size,
            offset,
        });
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.buf.len() as u32;
        for e in &self.entries {
            let name_bytes = e.name.as_bytes();
            // Central directory file header (46 bytes + filename)
            self.buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // signature
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // flags: UTF-8
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // method: STORE
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
            self.buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
            self.buf.extend_from_slice(&e.crc32.to_le_bytes());
            self.buf.extend_from_slice(&e.size.to_le_bytes());
            self.buf.extend_from_slice(&e.size.to_le_bytes());
            self.buf
                .extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.buf.extend_from_slice(&e.offset.to_le_bytes());
            self.buf.extend_from_slice(name_bytes);
        }
        let cd_size = (self.buf.len() as u32).saturating_sub(cd_offset);
        let count = self.entries.len() as u16;

        // End of central directory record (22 bytes)
        self.buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // start disk
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&cd_size.to_le_bytes());
        self.buf.extend_from_slice(&cd_offset.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
        self.buf
    }
}

/// Standard IEEE 802.3 CRC-32 checksum.
pub(super) fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}
