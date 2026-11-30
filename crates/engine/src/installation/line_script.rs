use encoding_rs::{GBK, SHIFT_JIS};
use formats::script::MjoFile;
use std::{
    fs,
    path::{Path, PathBuf},
};
use vm::ir::{self, Args, IrItem, IrModule, StrPayload};

/// The installed line-based localization reads one UTF-16LE file per object.
/// Only the executable linked to this reader runs the localized scripts.
pub(crate) fn directory(root: &Path) -> Option<PathBuf> {
    let directory = root.join("txt");
    let reader = root.join("hook.dll");
    if !directory.is_dir() || fs::metadata(&reader).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    let image = fs::read(reader).ok()?;
    let signature: Vec<_> = "read or pack mjo fail: %s"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    (image.starts_with(b"MZ") && image.windows(signature.len()).any(|s| s == signature))
        .then_some(directory)
}

pub(crate) fn uses_reader(image: &[u8]) -> bool {
    image
        .windows(10)
        .any(|s| s.eq_ignore_ascii_case(b"\0hook.dll\0"))
}

pub(crate) struct LineScripts {
    pub directory: PathBuf,
    pub localized: bool,
}

impl LineScripts {
    pub fn active_directory(&self) -> Option<&Path> {
        self.localized.then_some(self.directory.as_path())
    }

    /// A Japanese and a Chinese launch can use identically headed FCD files.
    /// Windows named the files with its active ACP and indexed the glyphs with it.
    pub fn foreign_cache_name(
        &self,
        path: &Path,
        face: &[u8],
        encoding: &'static encoding_rs::Encoding,
    ) -> bool {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return false;
        };
        let Some((_, suffix)) = stem.split_once('_') else {
            return false;
        };
        let Some((family, _)) = suffix.rsplit_once('_') else {
            return false;
        };
        if family.eq_ignore_ascii_case(&encoding.decode(face).0) {
            return false;
        }
        [GBK, SHIFT_JIS]
            .into_iter()
            .any(|other| other != encoding && family.eq_ignore_ascii_case(&other.decode(face).0))
    }
}

pub(crate) fn original_filename(name: &str) -> Option<String> {
    let (raw, _, error) = GBK.encode(name);
    if error {
        return None;
    }
    SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(&raw)
        .map(|s| s.into_owned())
}

fn translated_literal(item: &IrItem) -> bool {
    let payload = match item {
        IrItem::Insn { opcode: 0x840, .. } => return true,
        IrItem::Insn {
            opcode: 0x801,
            args: Args::Str(s),
        } => s,
        _ => return false,
    };
    match payload {
        StrPayload::Text(s) => !s.is_empty() && !s.as_bytes()[0].is_ascii(),
        StrPayload::Sjis(b) | StrPayload::Utf8(b) => b.first().is_some_and(|c| *c >= 0x81),
    }
}

fn continuation(items: &[IrItem]) -> bool {
    matches!(items, [
        IrItem::Insn { opcode: 0x841, .. },
        IrItem::Insn { opcode: 0x842, args: Args::ByteRun(command) },
        IrItem::Insn { opcode: 0x83a, .. },
        IrItem::Insn { opcode: 0x840, .. }, ..
    ] if command == b"n\0")
}

fn ansi_bytes(text: &str) -> Option<Vec<u8>> {
    let (bytes, _, unmappable) = GBK.encode(text);
    let mut bytes = if unmappable {
        // WideCharToMultiByte on the localized Windows installation uses '?'.
        let mut out = Vec::new();
        for c in text.chars() {
            let mut utf8 = [0; 4];
            let (encoded, _, bad) = GBK.encode(c.encode_utf8(&mut utf8));
            if bad {
                out.push(b'?');
            } else {
                out.extend_from_slice(&encoded);
            }
        }
        out
    } else {
        bytes.into_owned()
    };
    if bytes.len() >= u16::MAX as usize || bytes.contains(&0) {
        return None;
    }
    bytes.push(0);
    Some(bytes)
}

pub(crate) fn read(directory: &Path, filename: &str, object: &MjoFile) -> Option<MjoFile> {
    let leaf = Path::new(filename).file_name()?;
    let path = directory.join(leaf).with_extension("txt");
    if fs::metadata(&path).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let text = encoding_rs::UTF_16LE
        .decode_without_bom_handling_and_without_replacement(bytes.strip_prefix(&[0xff, 0xfe])?)?;
    translate(object, &text)
}

fn translate(object: &MjoFile, text: &str) -> Option<MjoFile> {
    let mut lines = text.lines();
    let mut ir = IrModule::from_mjo_v2(object);
    let mut input = std::mem::take(&mut ir.body).into_iter();
    while let Some(item) = input.next() {
        if !translated_literal(&item) {
            ir.body.push(item);
            continue;
        }
        let IrItem::Insn { opcode, .. } = item else {
            return None;
        };
        let line = lines.next()?;
        if opcode == 0x801 {
            if line.contains(r"\n") {
                return None;
            }
            ir.body.push(IrItem::Insn {
                opcode,
                args: Args::Str(StrPayload::Sjis(ansi_bytes(line)?)),
            });
            continue;
        }
        while continuation(input.as_slice()) {
            input.nth(3);
        }
        for (index, part) in line.split(r"\n").enumerate() {
            if index != 0 {
                ir.body.extend([
                    IrItem::Insn {
                        opcode: 0x841,
                        args: Args::None,
                    },
                    IrItem::Insn {
                        opcode: 0x842,
                        args: Args::ByteRun(b"n\0".to_vec()),
                    },
                    IrItem::Insn {
                        opcode: 0x83a,
                        args: Args::Sys06(1),
                    },
                ]);
            }
            ir.body.push(IrItem::Insn {
                opcode,
                args: Args::Text(StrPayload::Sjis(ansi_bytes(part)?)),
            });
        }
    }
    if lines.next().is_some() {
        return None;
    }
    // Symbolic branch, switch and function targets are assembled again at
    // their translated offsets, as in the native edition and its save files.
    MjoFile::parse(&ir::to_mjo_bytes(&ir).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ins(opcode: u16, args: Args) -> IrItem {
        IrItem::Insn { opcode, args }
    }
    #[test]
    fn mixed_installation_keeps_chinese_and_japanese_font_cells_separate() {
        let pack = LineScripts {
            directory: PathBuf::from("txt"),
            localized: true,
        };
        let face = SHIFT_JIS.encode("ＭＳ ゴシック").0;
        let japanese = Path::new("fc_ＭＳ ゴシック_052x104.fcd");
        let chinese = Path::new("fc_俵俽 僑僔僢僋_052x104.fcd");
        assert!(pack.foreign_cache_name(chinese, &face, SHIFT_JIS));
        assert!(pack.foreign_cache_name(japanese, &face, GBK));
        assert!(!pack.foreign_cache_name(chinese, &face, GBK));
        assert!(!pack.foreign_cache_name(japanese, &face, SHIFT_JIS));
    }

    #[test]
    fn line_counts_and_relocated_branches_follow_translated_text() {
        use ir::Target;
        let mut ir = IrModule::default();
        ir.main = Some(Target::Label("entry".into()));
        ir.entries.push((0x1234, Target::Label("end".into())));
        ir.body = vec![
            IrItem::Label("entry".into()),
            ins(0x82c, Args::RelT(Target::Label("end".into()))),
            ins(0x801, Args::Str(StrPayload::Text("bg01\0".into()))),
            ins(0x801, Args::Str(StrPayload::Text("字幕\0".into()))),
            ins(0x840, Args::Text(StrPayload::Text("最初\0".into()))),
            ins(0x841, Args::None),
            ins(0x842, Args::ByteRun(b"n\0".to_vec())),
            ins(0x83a, Args::Sys06(83)),
            ins(0x840, Args::Text(StrPayload::Text("続き\0".into()))),
            IrItem::Label("end".into()),
            ins(0x82b, Args::None),
        ];
        let source = MjoFile::parse(&ir::to_mjo_bytes(&ir).unwrap()).unwrap();
        assert!(translate(&source, "只给一行").is_none());
        let result = translate(&source, "选项\r\n第一行\\n第二行\\n第三行\r\n").unwrap();
        let offset = result.entries[0].offset as usize;
        assert_eq!(&result.data[offset..], &[0x2b, 0x08]);
        let delta = i32::from_le_bytes(result.data[2..6].try_into().unwrap());
        assert_eq!(6 + delta, offset as i32);
        for text in ["bg01", "选项", "第一行", "第二行", "第三行"] {
            let bytes = ansi_bytes(text).unwrap();
            assert!(result.data.windows(bytes.len()).any(|s| s == bytes));
        }
    }
}
