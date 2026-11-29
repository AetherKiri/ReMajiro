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
}

#[cfg(test)]
mod tests {
    use super::*;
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
