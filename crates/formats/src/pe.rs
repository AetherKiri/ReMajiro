//! Reads the installed engine's RT_STRING resources without loading an executable.
pub fn string_resource(bytes: &[u8], id: u16) -> Option<String> {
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
    let child = |directory: usize, key: Option<u32>| -> Option<u32> {
        let at = root.checked_add(directory)?;
        let count = usize::from(u16_at(at + 12)?) + usize::from(u16_at(at + 14)?);
        for i in 0..count {
            let entry = at.checked_add(16 + i * 8)?;
            let name = u32_at(entry)?;
            if key.is_none_or(|k| name == k) {
                return u32_at(entry + 4);
            }
        }
        None
    };
    let dir = |entry: u32| (entry & (1 << 31) != 0).then_some((entry & 0x7fff_ffff) as usize);
    let types = dir(child(0, Some(6))?)?;
    let langs = dir(child(types, Some(u32::from(id / 16) + 1))?)?;
    let leaf = child(langs, None)?;
    if leaf & (1 << 31) != 0 {
        return None;
    }
    let data = root.checked_add(leaf as usize)?;
    let payload = offset(u32_at(data)?)?;
    let block = bytes.get(payload..payload.checked_add(u32_at(data + 4)? as usize)?)?;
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
