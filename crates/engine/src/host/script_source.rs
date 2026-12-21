use super::native_script_filename;
use crate::patch::PatchBundle;
use crate::vfs::Vfs;
use formats::script::MjoFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vm::host::LoadedScript;
use vm::opcode::instruction_size;

// Some localized objects keep the original offsets but write past fixed-size
// TEXT_LINE slots. Consult the base archive only if the bytecode stops parsing.
fn localized_layout(vfs: &Vfs, filename: &str, script: &MjoFile) -> Option<Vec<u8>> {
    let mut ip = 0;
    while let Some(size) = instruction_size(&script.data, ip) {
        ip += size;
    }
    if ip == script.data.len() || !script.data.windows(2).any(|w| w == vm::text::GBK_NAME_SEPARATOR) {
        return None;
    }
    let base = MjoFile::parse(&vfs.original_scenario(filename)?).ok()?;
    let entry = |e: &formats::script::MjoEntry| (e.name_hash, e.offset);
    if base.main_offset != script.main_offset
        || !base.entries.iter().map(entry).eq(script.entries.iter().map(entry))
    {
        return None;
    }
    realign_text_slots(&script.data, &base.data)
}

// Preserve every translated string. Only accept the repair if all instructions,
// operands and string widths match the base object outside the string payloads.
fn realign_text_slots(mut patch: &[u8], base: &[u8]) -> Option<Vec<u8>> {
    if patch.len() <= base.len() { return None; }
    let mut aligned = Vec::with_capacity(base.len());
    while aligned.len() < base.len() {
        let ip = aligned.len();
        let size = instruction_size(base, ip)?;
        let original = &base[ip..ip + size];
        let (slot, rest) = patch.split_at_checked(size)?;
        let opcode = u16::from_le_bytes([original[0], original[1]]);
        let fixed = if matches!(opcode, 0x801 | 0x840) { 4 } else { size };
        if original[..fixed] != slot[..fixed] { return None; }
        aligned.extend_from_slice(slot);
        patch = rest;
        const RENDER: &[u8] = &[0x41, 0x08];
        if opcode == 0x840 && base[ip + size..].starts_with(RENDER) && !rest.starts_with(RENDER) {
            let surplus = rest.len().checked_sub(base.len() - aligned.len())?;
            let end = rest[..surplus + 2].windows(3).position(|w| w == [0, 0x41, 0x08])?;
            let excess = &rest[..end];
            if !excess.iter().all(|&b| b == 0) {
                fit_gbk_quote(&mut aligned[ip + 4..], excess)?;
            }
            patch = &rest[end + 1..];
        }
    }
    patch.is_empty().then_some(aligned)
}

// A closing 」 can spill into a trailing ASCII offset. The native 「 already
// separates the name, so the extra marker can give its two bytes to 」 and NUL.
fn fit_gbk_quote(text: &mut [u8], excess: &[u8]) -> Option<()> {
    let digits = excess.strip_prefix(&[0xb9])?.trim_ascii();
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit)
        || text.last() != Some(&0xa1) || text.contains(&0)
    {
        return None;
    }
    let marker = vm::text::encoded_char_indices(encoding_rs::GBK, text).find(|&i| {
        text[i..].strip_prefix(vm::text::GBK_NAME_SEPARATOR)
            .is_some_and(|s| s.starts_with(&[0xa1, 0xb8]))
    })?;
    text.copy_within(marker + 2.., marker);
    let len = text.len();
    text[len - 2..].copy_from_slice(&[0xb9, 0]);
    encoding_rs::GBK.decode_without_bom_handling_and_without_replacement(text)?;
    Some(())
}

#[cfg(test)]
mod localized_object_tests {
    use super::realign_text_slots;

    #[test]
    fn padding_must_leave_every_operand_at_its_original_offset() {
        let base = b"\x40\x08\x03\x00ab\0\x41\x08\x3a\x08\x01\x00";
        let patch = b"\x40\x08\x03\x00cd\0\0\0\x41\x08\x3a\x08\x01\x00";
        let aligned = realign_text_slots(patch, base).unwrap();
        assert_eq!(&aligned[4..7], b"cd\0");
        assert_eq!(&aligned[7..], &base[7..]);
        assert!(realign_text_slots(&aligned, base).is_none());
        let mut unrelated = *patch;
        unrelated[13] = 2;
        assert!(realign_text_slots(&unrelated, base).is_none());
        assert!(realign_text_slots(&patch[..8], base).is_none());
    }

    #[test]
    fn overflowing_quote_preserves_the_full_gbk_line() {
        let base = b"\x40\x08\x09\x00abcdefgh\0\x41\x08";
        let mut patch = base[..4].to_vec();
        patch.extend_from_slice(&encoding_rs::GBK.encode("名").0);
        patch.extend_from_slice(vm::text::GBK_NAME_SEPARATOR);
        patch.extend_from_slice(&encoding_rs::GBK.encode("「好」").0);
        patch.extend_from_slice(b"12345  \0\x41\x08");
        let aligned = realign_text_slots(&patch, base).unwrap();
        assert_eq!(encoding_rs::GBK.decode(&aligned[4..12]).0, "名「好」");
        assert_eq!(&aligned[12..], b"\0\x41\x08");
        patch[14] = b'x';
        assert!(realign_text_slots(&patch, base).is_none());
    }
}

pub(crate) trait ScriptSource {
    fn resolve(&self, name: &str) -> Option<LoadedScript>;
}
pub(crate) struct MjoSource<'a> {
    pub(crate) vfs: &'a Vfs,
    pub(crate) patch: Option<&'a PatchBundle>,
}
impl ScriptSource for MjoSource<'_> {
    fn resolve(&self, name: &str) -> Option<LoadedScript> {
        let filename = native_script_filename(name);
        let data = self.vfs.find(&filename)?;
        let mut mjo = MjoFile::parse(&data).ok()?;
        if let Some(localized) = self.vfs.line_scripts.as_ref().and_then(|pack| pack.active_directory())
            .and_then(|directory| crate::installation::line_script::read(directory, &filename, &mjo)) {
            mjo = localized;
        } else if let Some(code) = localized_layout(self.vfs, &filename, &mjo) {
            mjo.data_size = code.len() as u32;
            mjo.data = code;
        }
        if let Some(patch) = self.patch {
            match patch.apply_script_transitions(&filename, &mut mjo.data) {
                Ok(0) => {}
                Ok(count) => {
                    eprintln!(
                        "[PATCH] {}: replaced {} dot-matrix transition request(s) with fade",
                        filename, count
                    )
                }
                Err(error) => {
                    eprintln!(
                        "[PATCH] {}: transition override ignored: {}", filename, error
                    )
                }
            }
        }
        Some(loaded_script(filename, mjo))
    }
}
pub(crate) fn loaded_script(filename: String, mjo: MjoFile) -> LoadedScript {
    LoadedScript {
        name: filename,
        code_crc32: formats::crypto::crc32(&mjo.data),
        code: mjo.data,
        main_offset: mjo.main_offset,
        line_count: mjo.line_count,
        entries: mjo.entries.iter().map(|e| (e.name_hash, e.offset)).collect(),
    }
}
pub struct IrSource<'a> {
    pub(crate) root: &'a Path,
}
impl IrSource<'_> {
    fn find(&self, stem: &str) -> Option<PathBuf> {
        let wanted = stem.to_ascii_lowercase();
        let mut result = None;
        let mut stack = vec![self.root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ir"))
                    && path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.to_ascii_lowercase() == wanted)
                {
                    result = Some(path);
                    break;
                }
            }
            if result.is_some() {
                break;
            }
        }
        result
    }
}
#[derive(Default)]
pub struct IrTranslations {
    pub text: Vec<(u32, crate::patch::Message)>,
    pub display: Vec<crate::patch::Message>,
    pub identity_expected: bool,
}
impl IrSource<'_> {
    pub fn resolve_with_translations(
        &self,
        name: &str,
    ) -> Option<(LoadedScript, IrTranslations)> {
        let filename = native_script_filename(name);
        let stem = filename.strip_suffix(".mjo").unwrap_or(&filename);
        let path = self.find(stem)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "[IR] ERROR {:?}: read {}: {error} — falling back to archive",
                    name, path.display()
                );
                return None;
            }
        };
        match assemble_ir(filename, &text) {
            Ok((loaded, translations)) => {
                eprintln!("[SCRIPT] IR override {:?} from {}", name, path.display());
                Some((loaded, translations))
            }
            Err(error) => {
                eprintln!(
                    "[IR] ERROR {:?}: assembly failed: {error} — falling back to archive",
                    name
                );
                None
            }
        }
    }
}
fn assemble_ir(
    filename: String,
    text: &str,
) -> Result<(LoadedScript, IrTranslations), String> {
    let module = vm::ir::from_text(text)?;
    let identity_expected = module.version == vm::ir::IrVersion::V1;
    let translations = IrTranslations {
        text: module
            .text_translations()
            .into_iter()
            .map(|(offset, source, text)| (
                offset,
                crate::patch::Message {
                    source,
                    text,
                },
            ))
            .collect(),
        display: module
            .display_translations()
            .into_iter()
            .filter_map(|(pattern, payload, text)| {
                let source = pattern.or(payload)?;
                Some(crate::patch::Message {
                    source: Some(source),
                    text,
                })
            })
            .collect(),
        identity_expected,
    };
    let bytes = vm::ir::to_mjo_bytes(&module)?;
    let mjo = MjoFile::parse(&bytes)
        .map_err(|error| format!("assembled bytes failed MJO parse: {error:?}"))?;
    Ok((loaded_script(filename, mjo), translations))
}
pub(crate) struct MemoryIrSource {
    pub(crate) files: Arc<HashMap<String, String>>,
}
impl MemoryIrSource {
    pub fn resolve_with_translations(
        &self,
        name: &str,
    ) -> Option<(LoadedScript, IrTranslations)> {
        let filename = native_script_filename(name);
        let stem = filename.strip_suffix(".mjo").unwrap_or(&filename);
        let text = self.files.get(&stem.to_ascii_lowercase())?;
        match assemble_ir(filename, text) {
            Ok((loaded, translations)) => {
                eprintln!(
                    "[SCRIPT] IR override {:?} from in-memory patch scripts", name
                );
                Some((loaded, translations))
            }
            Err(error) => {
                eprintln!(
                    "[IR] ERROR {:?}: assembly failed: {error} — falling back to archive",
                    name
                );
                None
            }
        }
    }
}
impl ScriptSource for MemoryIrSource {
    fn resolve(&self, name: &str) -> Option<LoadedScript> {
        self.resolve_with_translations(name).map(|(loaded, _)| loaded)
    }
}
impl ScriptSource for IrSource<'_> {
    fn resolve(&self, name: &str) -> Option<LoadedScript> {
        self.resolve_with_translations(name).map(|(loaded, _)| loaded)
    }
}

