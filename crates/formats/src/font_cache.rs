//! Native Majiro FCD glyph cache. Code-page bytes form the little-endian character index.
const WIDTHS: usize = 0x10c;
const OFFSETS: usize = WIDTHS + 65536;
const HEADER: usize = OFFSETS + 65536 * 4 + 12;

pub struct FontCache {
    bytes: Vec<u8>,
    data_len: usize,
    name_len: usize,
    pub antialiased: bool,
    pub proportional: bool,
    pub width: u32,
    pub height: u32,
}

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

impl FontCache {
    /// A fresh installation has the cache geometry before it has any saved cells.
    pub fn empty(face: &[u8], width: u32, height: u32) -> Option<Self> {
        if face.is_empty() || face.len() >= 260 || !(1..=4096).contains(&width)
            || !(4..=4096).contains(&height) || height % 4 != 0 {
            return None;
        }
        Some(Self { bytes: face.to_vec(), name_len: face.len(), data_len: 0,
            antialiased: false, proportional: false, width, height })
    }
    pub fn identity(header: &[u8]) -> Option<(&[u8], u32, u32)> {
        let name_len = header.get(..260)?.iter().position(|&v| v == 0)?;
        let width = word(header, 260)?;
        let height = word(header, 264)?;
        (name_len != 0 && (1..=4096).contains(&width) && (4..=4096).contains(&height)
            && height % 4 == 0).then_some((&header[..name_len], width, height))
    }
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        let (name, width, height) = Self::identity(&bytes)?;
        let name_len = name.len();
        let data_len = word(&bytes, HEADER - 8)? as usize;
        if data_len > bytes.len().checked_sub(HEADER)? {
            return None;
        }
        Some(Self {
            bytes,
            antialiased: false,
            proportional: false,
            name_len,
            width,
            height,
            data_len,
        })
    }

    pub fn face(&self) -> &[u8] { &self.bytes[..self.name_len] }

    pub fn matches(&self, face: &[u8], width: u32, height: u32) -> bool {
        self.bytes[..self.name_len].eq_ignore_ascii_case(face)
            && (self.width, self.height) == (width, height)
    }

    pub fn glyph(&self, code: u16) -> Option<(usize, &[u8])> {
        let index = usize::from(code);
        let width = usize::from(*self.bytes.get(WIDTHS + index)?);
        let start = word(&self.bytes, OFFSETS + index * 4)? as usize;
        let end = start.checked_add(width * (self.height / 4) as usize)?;
        if width == 0 || start == 0 || end > self.data_len {
            return None;
        }
        Some((width, &self.bytes[HEADER + start..HEADER + end]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_native_code_page_offsets_and_rejects_short_masks() {
        let mut data = vec![0; HEADER + 8];
        data[..4].copy_from_slice(b"Face");
        let code = u16::from_le_bytes([0x82, 0xa0]);
        let offset = OFFSETS + usize::from(code) * 4;
        data[260..264].copy_from_slice(&4u32.to_le_bytes());
        data[264..268].copy_from_slice(&8u32.to_le_bytes());
        data[HEADER - 8..HEADER - 4].copy_from_slice(&8u32.to_le_bytes());
        data[WIDTHS + usize::from(code)] = 2;
        data[offset..offset + 4].copy_from_slice(&4u32.to_le_bytes());
        data[HEADER + 4..].copy_from_slice(&[255, 0, 127, 63]);
        let cache = FontCache::parse(data.clone()).unwrap();
        assert!(cache.matches(b"Face", 4, 8));
        assert_eq!(cache.glyph(code), Some((2, &[255, 0, 127, 63][..])));
        assert!(cache.glyph(code.swap_bytes()).is_none());
        data[offset..offset + 4].copy_from_slice(&6u32.to_le_bytes());
        assert!(FontCache::parse(data).unwrap().glyph(code).is_none());
    }
}
