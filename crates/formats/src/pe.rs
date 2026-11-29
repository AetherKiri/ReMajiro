//! Reads the installed game's Win32 resource directory as data.
use crate::dialog::Dialog;

enum Key<'a> {
    Id(u32),
    Name(&'a str),
    First,
}
fn resource<'a>(bytes: &'a [u8], kind: u32, item: Key<'_>) -> Option<&'a [u8]> {
    let u16_at = |o: usize| {
        Some(u16::from_le_bytes(
            bytes.get(o..o.checked_add(2)?)?.try_into().ok()?,
        ))
    };
    let u32_at = |o: usize| {
        Some(u32::from_le_bytes(
            bytes.get(o..o.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    if bytes.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3c)? as usize;
    if bytes.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let optional = pe.checked_add(24)?;
    let sections = optional.checked_add(u16_at(pe + 20)? as usize)?;
    let directories = match u16_at(optional)? {
        0x10b => 96,
        0x20b => 112,
        _ => return None,
    };
    let section_count = u16_at(pe + 6)? as usize;
    let offset = |rva: u32| -> Option<usize> {
        for i in 0..section_count {
            let at = sections.checked_add(i * 40)?;
            let base = u32_at(at + 12)?;
            if let Some(delta) = rva.checked_sub(base) {
                if delta < u32_at(at + 16)? {
                    return Some(u32_at(at + 20)?.checked_add(delta)? as usize);
                }
            }
        }
        None
    };
    let root = offset(u32_at(optional + directories + 16)?)?;
    let child = |directory: usize, key: Key<'_>| -> Option<u32> {
        let at = root.checked_add(directory)?;
        let count = usize::from(u16_at(at + 12)?) + usize::from(u16_at(at + 14)?);
        for i in 0..count {
            let entry = at.checked_add(16 + i * 8)?;
            let name = u32_at(entry)?;
            let matches = match key {
                Key::First => true,
                Key::Id(id) => name == id,
                Key::Name(expected) if name >> 31 != 0 => {
                    let start = root.checked_add((name & 0x7fff_ffff) as usize)?;
                    let count = u16_at(start)? as usize;
                    let raw = bytes.get(start + 2..(start + 2).checked_add(count * 2)?)?;
                    raw.chunks_exact(2)
                        .map(|x| u16::from_le_bytes([x[0], x[1]]))
                        .eq(expected.encode_utf16())
                }
                Key::Name(_) => false,
            };
            if matches {
                return u32_at(entry + 4);
            }
        }
        None
    };
    let dir = |entry: u32| (entry & (1 << 31) != 0).then_some((entry & 0x7fff_ffff) as usize);
    let types = dir(child(0, Key::Id(kind))?)?;
    let langs = dir(child(types, item)?)?;
    let leaf = child(langs, Key::First)?;
    if leaf & (1 << 31) != 0 {
        return None;
    }
    let data = root.checked_add(leaf as usize)?;
    let payload = offset(u32_at(data)?)?;
    bytes.get(payload..payload.checked_add(u32_at(data + 4)? as usize)?)
}

pub fn dialog_resource(bytes: &[u8], name: &str) -> Option<Dialog> {
    Dialog::parse(resource(bytes, 5, Key::Name(name))?)
}

pub fn string_resource(bytes: &[u8], id: u16) -> Option<String> {
    let block = resource(bytes, 6, Key::Id(u32::from(id / 16) + 1))?;
    let mut cursor = 0;
    for slot in 0..=id % 16 {
        let count = usize::from(u16::from_le_bytes(
            block.get(cursor..cursor + 2)?.try_into().ok()?,
        ));
        cursor += 2;
        let value = block.get(cursor..cursor + count * 2)?;
        if slot == id % 16 {
            let chars: Vec<_> = value
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect();
            return String::from_utf16(&chars).ok();
        }
        cursor += count * 2;
    }
    None
}

pub fn menu_resource(bytes: &[u8], name: &str) -> Option<Vec<crate::menu::MenuItem>> {
    crate::menu::parse(resource(bytes, 4, Key::Name(name))?)
}
