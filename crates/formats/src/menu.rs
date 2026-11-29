//! Standard and extended Win32 MENU resources embedded in a game executable.
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub id: u32,
    pub label: String,
    pub children: Vec<MenuItem>,
    pub enabled: bool,
    pub checked: bool,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    remaining: usize,
    extended: bool,
}
impl Reader<'_> {
    fn word(&mut self) -> Option<u16> {
        let raw = self.bytes.get(self.offset..self.offset.checked_add(2)?)?;
        self.offset += 2;
        Some(u16::from_le_bytes(raw.try_into().ok()?))
    }
    fn dword(&mut self) -> Option<u32> {
        let low = u32::from(self.word()?);
        Some(low | (u32::from(self.word()?) << 16))
    }
    fn items(&mut self, depth: usize) -> Option<Vec<MenuItem>> {
        if depth > 16 {
            return None;
        }
        let mut items = Vec::new();
        loop {
            self.remaining = self.remaining.checked_sub(1)?;
            let (popup, last, state, id) = if self.extended {
                self.offset = self.offset.next_multiple_of(4);
                let _kind = self.dword()?;
                let state = self.dword()?;
                let id = self.dword()?;
                let info = self.word()?;
                (info & 1 != 0, info & 128 != 0, state, id)
            } else {
                let info = self.word()?;
                let popup = info & 16 != 0;
                let id = if popup { 0 } else { u32::from(self.word()?) };
                (popup, info & 128 != 0, u32::from(info), id)
            };
            let mut label = Vec::new();
            loop {
                let c = self.word()?;
                if c == 0 {
                    break;
                }
                label.push(c);
            }
            if self.extended && popup {
                self.offset = self.offset.next_multiple_of(4);
                self.dword()?;
            }
            items.push(MenuItem {
                id,
                label: String::from_utf16(&label).ok()?,
                children: if popup {
                    self.items(depth + 1)?
                } else {
                    Vec::new()
                },
                enabled: state & 3 == 0,
                checked: state & 8 != 0,
            });
            if last {
                return Some(items);
            }
        }
    }
}

pub fn parse(bytes: &[u8]) -> Option<Vec<MenuItem>> {
    let mut reader = Reader {
        bytes,
        offset: 0,
        remaining: 1024,
        extended: false,
    };
    reader.extended = match reader.word()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let first = reader.word()?;
    reader.offset += usize::from(first);
    reader.items(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_both_retail_resource_layouts_and_truncation() {
        let classic = [0x90, 0, 70, 0, 0, 0, 0x88, 0, 0x66, 0x9c, 67, 0, 0, 0];
        let mut simple = vec![0; 4];
        simple.extend(classic);
        let mut extended = vec![1, 0, 4, 0, 0, 0, 0, 0];
        extended.extend([
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x81, 0, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        extended.extend([
            0, 0, 0, 0, 8, 0, 0, 0, 0x66, 0x9c, 0, 0, 0x80, 0, 67, 0, 0, 0,
        ]);
        for data in [simple, extended] {
            let menu = parse(&data).unwrap();
            assert_eq!(menu[0].label, "F");
            let item = &menu[0].children[0];
            assert_eq!(
                (item.id, item.label.as_str(), item.checked),
                (40038, "C", true)
            );
            assert!(parse(&data[..data.len() - 1]).is_none());
        }
    }
}
