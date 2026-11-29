//! Standard and extended Win32 dialog templates. Coordinates remain in dialog units.
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    Ordinal(u16),
    Text(String),
}
impl Field {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(value) => value,
            _ => "",
        }
    }
}
#[derive(Debug, Clone)]
pub struct Control {
    pub id: u32,
    pub style: u32,
    pub rect: [i16; 4],
    pub class: Field,
    pub title: Field,
}
#[derive(Debug, Clone)]
pub struct Dialog {
    pub title: String,
    pub size: [i16; 2],
    pub font: Option<(u16, String)>,
    pub controls: Vec<Control>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let bytes = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(bytes)
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn dword(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn rect(&mut self) -> Option<[i16; 4]> {
        Some([
            self.word()? as i16,
            self.word()? as i16,
            self.word()? as i16,
            self.word()? as i16,
        ])
    }
    fn field(&mut self) -> Option<Field> {
        let mut unit = self.word()?;
        if unit == u16::MAX {
            return self.word().map(Field::Ordinal);
        }
        let mut chars = Vec::new();
        while unit != 0 {
            chars.push(unit);
            unit = self.word()?;
        }
        String::from_utf16(&chars).ok().map(Field::Text)
    }
}
impl Dialog {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let extended = bytes.starts_with(&[1, 0, 255, 255]);
        let mut r = Reader { bytes, pos: 0 };
        let style = if extended {
            r.take(12)?;
            r.dword()?
        } else {
            let style = r.dword()?;
            r.take(4)?;
            style
        };
        let count = r.word()? as usize;
        let [_, _, w, h] = r.rect()?;
        if w <= 0 || h <= 0 || count > bytes.len() / 18 {
            return None;
        }
        r.field()?;
        r.field()?;
        let title = r.field()?.text().to_owned();
        let font = if style & 0x40 != 0 {
            let size = r.word()?;
            if extended {
                r.take(4)?;
            }
            Some((size, r.field()?.text().to_owned()))
        } else {
            None
        };
        let mut controls = Vec::with_capacity(count);
        for _ in 0..count {
            r.take(r.pos.wrapping_neg() & 3)?;
            let style = if extended {
                r.take(8)?;
                r.dword()?
            } else {
                let style = r.dword()?;
                r.take(4)?;
                style
            };
            let rect = r.rect()?;
            let id = if extended {
                r.dword()?
            } else {
                u32::from(r.word()?)
            };
            let class = r.field()?;
            let title = r.field()?;
            let extra = usize::from(r.word()?);
            if extra != 0 {
                // Standard creation data counts its size word; DLGITEMTEMPLATEEX
                // stores the size of the following data only.
                r.take(if extended {
                    extra
                } else {
                    extra.checked_sub(2)?
                })?;
            }
            controls.push(Control {
                id,
                style,
                rect,
                class,
                title,
            });
        }
        Some(Self {
            title,
            size: [w, h],
            font,
            controls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_standard_and_extended_controls_and_rejects_truncation() {
        for extended in [false, true] {
            let mut bytes = vec![0; if extended { 26 } else { 18 }];
            if extended {
                bytes[..4].copy_from_slice(&[1, 0, 255, 255]);
            }
            let offset = if extended { 16 } else { 8 };
            bytes[offset..offset + 2].copy_from_slice(&1u16.to_le_bytes());
            bytes[offset + 6..offset + 8].copy_from_slice(&80i16.to_le_bytes());
            bytes[offset + 8..offset + 10].copy_from_slice(&40i16.to_le_bytes());
            bytes.extend_from_slice(&[0, 0, 0, 0, b'T', 0, 0, 0]);
            bytes.resize((bytes.len() + 3) & !3, 0);
            let mut item = vec![0; if extended { 24 } else { 18 }];
            let id = if extended { 20 } else { 16 };
            item[id..id + 2].copy_from_slice(&7u16.to_le_bytes());
            bytes.extend(item);
            bytes.extend_from_slice(&[255, 255, 128, 0, b'A', 0, 0, 0, 0, 0]);
            let dlg = Dialog::parse(&bytes).unwrap();
            assert_eq!((dlg.title.as_str(), dlg.size), ("T", [80, 40]));
            assert_eq!(dlg.controls[0].id, 7);
            assert_eq!(dlg.controls[0].class, Field::Ordinal(128));
            assert_eq!(dlg.controls[0].title.text(), "A");
            assert!(Dialog::parse(&bytes[..bytes.len() - 1]).is_none());
        }
    }
}
