use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

pub(crate) struct PackagedFace {
    pub family: String,
    pub index: u32,
    pub bytes: std::sync::Arc<[u8]>,
}

/// Declarative text and font settings embedded by a translated edition.
#[derive(Default)]
pub struct FontPatch {
    substitutions: HashMap<char, char>,
    pub(super) script_encoding: Option<&'static str>,
    pub(crate) packaged: Option<PackagedFace>,
    pub(crate) face: Option<String>,
    pub(crate) charset: Option<u8>,
    pub(crate) resources: Vec<PathBuf>,
}

impl FontPatch {
    pub(crate) fn read(image: &[u8], root: &Path) -> Self {
        const LIMIT: usize = 512 * 1024;
        let marker = b"\"font_manager\"";
        for (pos, _) in image
            .windows(marker.len())
            .enumerate()
            .filter(|(_, v)| *v == marker)
        {
            let low = pos.saturating_sub(LIMIT);
            let start = image[low..pos]
                .iter()
                .rposition(|&v| v == 0)
                .map_or(low, |i| low + i + 1);
            let buf = &image[start..image.len().min(start.saturating_add(LIMIT))];
            let json = buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(buf);
            if !json
                .iter()
                .find(|c| !c.is_ascii_whitespace())
                .is_some_and(|b| *b == b'{')
            {
                continue;
            }
            let Some(Ok(obj)) = serde_json::Deserializer::from_slice(json)
                .into_iter::<Value>()
                .next()
            else {
                continue;
            };
            if !obj["font_manager"].is_object() {
                continue;
            }
            let sub = &obj["character_substitution"];
            let mut result = Self::default();
            if sub["enable"] == true {
                if let (Some(source), Some(target)) = (
                    sub["source_characters"].as_str(),
                    sub["target_characters"].as_str(),
                ) {
                    if source.chars().count() == target.chars().count() {
                        result
                            .substitutions
                            .extend(source.chars().zip(target.chars()));
                    }
                }
            }
            let fonts = &obj["font_manager"];
            if fonts["enable"] == true {
                let creation = &fonts["spoof_creation"];
                if creation["enable"] == true {
                    result.face = creation["override_face"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    result.charset = creation["override_charset"]
                        .as_u64()
                        .and_then(|v| u8::try_from(v).ok());
                }
                if let Some(files) = fonts["resource_files"].as_array() {
                    for file in files.iter().filter_map(Value::as_str) {
                        let file = file.replace('\\', "/");
                        let path = Path::new(&file);
                        if !file.contains(':')
                            && path.components().all(|c| matches!(c, Component::Normal(_)))
                            && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                                ["ttf", "otf", "ttc"]
                                    .iter()
                                    .any(|v| s.eq_ignore_ascii_case(v))
                            })
                        {
                            result.resources.push(root.join(path));
                        }
                    }
                }
            }
            return result;
        }
        Self::default()
    }

    pub(crate) fn glyph(&self, source: char) -> char {
        self.substitutions.get(&source).copied().unwrap_or(source)
    }

    /// Longinus editions keep the script and FCD indices in CP932. The installed
    /// TextOutA table selects a GBK glyph only when the engine draws that cell.
    pub(super) fn apply_longinus(&mut self, root: &Path, executable: &str) {
        let Ok(bytes) = std::fs::read(root.join("Longinus.ini")) else {
            return;
        };
        let config = if bytes.starts_with(&[0xff, 0xfe]) {
            encoding_rs::UTF_16LE.decode(&bytes).0
        } else {
            String::from_utf8_lossy(&bytes)
        };
        let mut values = HashMap::new();
        let mut section = String::new();
        for line in config.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = name.to_ascii_lowercase();
            } else if let Some((key, value)) = line.split_once('=') {
                values.insert(
                    (section.clone(), key.trim().to_ascii_lowercase()),
                    value.trim(),
                );
            }
        }
        let get =
            |section: &str, key: &str| values.get(&(section.to_owned(), key.to_owned())).copied();
        if !get("filename", "exe").is_some_and(|name| name.eq_ignore_ascii_case(executable))
            || get("settings", "textouta") != Some("1")
            || get("textouta", "tbl_mapped") != Some("1")
        {
            return;
        }
        let Some(name) = get("textouta", "tbl") else {
            return;
        };
        let name = name.replace('\\', "/");
        let path = Path::new(&name);
        if name.contains(':') || !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return;
        }
        let path = root.join(path);
        if !std::fs::metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() <= 2 * 65536 && m.len() % 2 == 0)
        {
            return;
        }
        let Ok(table) = std::fs::read(path) else {
            return;
        };
        let mapping = longinus_table(&table);
        if mapping.is_empty() {
            return;
        }
        self.substitutions.extend(mapping);
        self.script_encoding = Some("CP932");
        if get("settings", "createfontindirect") == Some("1") {
            if let Some(value) = get("createfontindirect", "charset") {
                self.charset = value
                    .strip_prefix("0x")
                    .map_or_else(|| value.parse().ok(), |n| u8::from_str_radix(n, 16).ok());
            }
        }
        if get("settings", "changeface") == Some("1") {
            self.face = get("changeface", "face")
                .filter(|v| !v.is_empty())
                .map(str::to_owned);
        }
    }
}

fn longinus_table(rows: &[u8]) -> HashMap<char, char> {
    fn character(code: u16, encoding: &'static encoding_rs::Encoding) -> Option<char> {
        let bytes = code.to_be_bytes();
        let bytes = if code < 256 { &bytes[1..] } else { &bytes[..] };
        let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
        let mut chars = text.chars();
        let ch = chars.next()?;
        chars.next().is_none().then_some(ch)
    }
    rows.chunks_exact(2)
        .enumerate()
        .filter_map(|(i, row)| {
            let code = u16::from_le_bytes([row[0], row[1]]);
            if code == 0 {
                return None;
            }
            Some((
                character(u16::try_from(i).ok()?, encoding_rs::SHIFT_JIS)?,
                character(code, encoding_rs::GBK)?,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn longinus_table_selects_the_chinese_glyph_at_the_original_script_index() {
        let source = 0x8fb2; // 彰 in CP932
        let mut data = vec![0; (source + 1) * 2];
        data[source * 2..].copy_from_slice(&0xc6dau16.to_le_bytes()); // 期 in GBK
        let mapping = longinus_table(&data);
        assert_eq!(mapping.get(&'彰'), Some(&'期'));
    }
    #[test]
    fn localized_resources_and_glyphs_are_specific_to_the_selected_executable() {
        let settings = r#"{"character_substitution":{"enable":true,"source_characters":"説費","target_characters":"说费"},"font_manager":{"enable":true,"spoof_creation":{"enable":true,"override_face":"SimHei","override_charset":0},"resource_files":["type\\face.ttf","../outside.ttf"]}}"#;
        let b = [&b"MZ\0"[..], settings.as_bytes(), b"non-json trailer"].concat();
        let p = FontPatch::read(&b, Path::new("game"));
        assert_eq!(
            (p.glyph('費'), p.glyph('人'), p.face.as_deref(), p.charset),
            ('费', '人', Some("SimHei"), Some(0))
        );
        assert_eq!(p.resources, [Path::new("game/type/face.ttf")]);
        assert_eq!(FontPatch::read(b"MZ", Path::new("game")).glyph('費'), '費');
    }
}
