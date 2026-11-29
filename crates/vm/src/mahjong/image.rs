//! Data and stack for the installed game's integer tile-rule kernel.
use super::editions::EDITIONS;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub(super) const SCRATCH: u32 = 0x0200_0000;
pub(super) const SCRATCH_SIZE: usize = 256 * 1024;
const PAGE: usize = 4096;

#[derive(Clone, Copy)]
pub(super) enum Service {
    Arguments,
    Result,
    Hash,
    Variable,
    MissingVariable,
    InvalidRule,
    Random,
    Copy,
    Fill,
    Difficulty,
    Cookie,
}

pub(super) struct Edition {
    pub checksum: u32,
    pub entries: &'static [u32],
    pub spans: &'static [(u32, u32)],
    pub services: &'static [(u32, Service)],
    pub cookie: u32,
}

pub(super) struct Memory {
    base: u32,
    image: Vec<u8>,
    writable: Vec<bool>,
    scratch: Vec<u8>,
    saved_pages: HashMap<usize, Box<[u8]>>,
}

pub(super) type Result<T> = std::result::Result<T, String>;

impl Memory {
    pub fn open(path: &Path) -> Result<(Self, &'static Edition)> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let mut header = [0; 64];
        let mut read = |at: u64, dest: &mut [u8]| -> Result<()> {
            file.seek(SeekFrom::Start(at))
                .and_then(|_| file.read_exact(dest))
                .map_err(|e| e.to_string())
        };
        let u16at = |b: &[u8], n| u16::from_le_bytes(b[n..][..2].try_into().unwrap());
        let u32at = |b: &[u8], n| u32::from_le_bytes(b[n..][..4].try_into().unwrap());
        read(0, &mut header)?;
        if &header[..2] != b"MZ" {
            return Err("missing Majiro PE".into());
        }
        let pe = u64::from(u32at(&header, 60));
        read(pe, &mut header)?;
        let count = u16at(&header, 6);
        let optional = u16at(&header, 20);
        if &header[..4] != b"PE\0\0" || u16at(&header, 4) != 0x14c || optional < 64 || count > 96 {
            return Err("invalid Majiro PE32 header".into());
        }
        read(pe + 24, &mut header)?;
        let base = u32at(&header, 28);
        let size = u32at(&header, 56) as usize;
        if u16at(&header, 0) != 0x10b
            || size == 0
            || size > 32 * 1024 * 1024
            || base
                .checked_add(size as u32)
                .is_none_or(|end| end >= SCRATCH)
        {
            return Err("invalid tile rule image size".into());
        }
        let mut image = vec![0; size];
        let mut writable = vec![false; size.div_ceil(PAGE)];
        for index in 0..count {
            let mut section = [0; 40];
            read(
                pe + 24 + u64::from(optional) + 40 * u64::from(index),
                &mut section,
            )?;
            let rva = u32at(&section, 12) as usize;
            let raw = u32at(&section, 16) as usize;
            let virtual_size = u32at(&section, 8) as usize;
            let mapped = if virtual_size == 0 { raw } else { virtual_size };
            let len = raw.min(mapped);
            let end = rva
                .checked_add(mapped)
                .filter(|&n| n <= size)
                .ok_or("invalid tile rule PE section")?;
            if len != 0 {
                read(u64::from(u32at(&section, 20)), &mut image[rva..rva + len])?;
            }
            if rva < end && u32at(&section, 36) & 0x80000000 != 0 {
                writable[rva / PAGE..end.div_ceil(PAGE)].fill(true);
            }
        }
        let memory = Self {
            base,
            image,
            writable,
            scratch: vec![0; SCRATCH_SIZE],
            saved_pages: HashMap::new(),
        };
        let edition = EDITIONS
            .iter()
            .find(|e| {
                let mut crc = crc32fast::Hasher::new();
                for &(lo, hi) in e.spans {
                    let Ok(data) = memory.read(lo, (hi - lo) as usize) else {
                        return false;
                    };
                    crc.update(data);
                }
                crc.finalize() == e.checksum
            })
            .ok_or("unrecognized Majiro tile-rule revision")?;
        Ok((memory, edition))
    }

    pub fn read(&self, at: u32, len: usize) -> Result<&[u8]> {
        let (base, data) = if at >= SCRATCH {
            (SCRATCH, &self.scratch)
        } else {
            (self.base, &self.image)
        };
        let index = at.wrapping_sub(base) as usize;
        index
            .checked_add(len)
            .and_then(|end| data.get(index..end))
            .ok_or_else(|| format!("tile read outside data at {at:#x}"))
    }
    pub fn finish_turn(&mut self, commit: bool) {
        for (page, bytes) in self.saved_pages.drain() {
            if !commit {
                let start = page * PAGE;
                self.image[start..start + bytes.len()].copy_from_slice(&bytes);
            }
        }
    }
    pub fn write(&mut self, at: u32, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let (base, target) = if at >= SCRATCH {
            (SCRATCH, &mut self.scratch)
        } else {
            let start = at.wrapping_sub(self.base) as usize;
            let end = start.checked_add(data.len()).ok_or("tile write overflow")?;
            if end > self.image.len() {
                return Err("tile write outside image".into());
            }
            if !self
                .writable
                .get(start / PAGE..end.div_ceil(PAGE))
                .is_some_and(|pages| pages.iter().all(|p| *p))
            {
                return Err(format!("tile write outside mutable data at {at:#x}"));
            }
            for page in start / PAGE..end.div_ceil(PAGE) {
                self.saved_pages.entry(page).or_insert_with(|| {
                    let offset = page * PAGE;
                    self.image[offset..(offset + PAGE).min(self.image.len())].into()
                });
            }
            (self.base, &mut self.image)
        };
        let i = at.wrapping_sub(base) as usize;
        let buf = i
            .checked_add(data.len())
            .and_then(|end| target.get_mut(i..end))
            .ok_or("tile write outside image")?;
        buf.copy_from_slice(data);
        Ok(())
    }
    pub fn word(&self, at: u32) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read(at, 4)?.try_into().unwrap()))
    }
    pub fn put(&mut self, at: u32, value: u32) -> Result<()> {
        self.write(at, &value.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_turn_restores_cross_page_writes_and_keeps_completed_turns() {
        let mut memory = Memory {
            base: 0,
            image: vec![0; PAGE + 3],
            writable: vec![true, true],
            scratch: Vec::new(),
            saved_pages: HashMap::new(),
        };
        let address = PAGE as u32 - 1;
        memory.put(address, 0x76543210).unwrap();
        memory.finish_turn(true);
        memory.put(address, 1).unwrap();
        memory.put(address, 2).unwrap();
        memory.finish_turn(false);
        assert_eq!(memory.word(address).unwrap(), 0x76543210);
        assert!(memory.saved_pages.is_empty());
    }
}
