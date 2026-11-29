use super::Installation;
use fontdue::{Font, FontSettings};
use std::{fs, path::Path};
use ttf_parser::{name_id, Face};

const MAX_FONT_BYTES: u64 = 48 * 1024 * 1024;

fn face_key(name: &str) -> String {
    name.chars()
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| {
            let ch = if ('！'..='～').contains(&ch) {
                char::from_u32(ch as u32 - 0xfee0).unwrap_or(ch)
            } else {
                ch
            };
            ch.to_ascii_lowercase()
        })
        .collect()
}

fn face_match(requested: &str, name: &str) -> u8 {
    let name = face_key(name);
    if name == requested {
        return 2;
    }
    match (requested, name.as_str()) {
        ("mspゴシック" | "mspgothic", "msゴシック" | "msgothic")
        | ("msp明朝" | "mspmincho", "ms明朝" | "msmincho") => 1,
        _ => 0,
    }
}

fn font_directory(name: &str) -> bool {
    ["font", "字体", "字體", "フォント"]
        .iter()
        .any(|token| name.contains(token))
}

impl Installation {
    pub fn edition_font(
        &mut self,
        encoding: &str,
        mut read_archive: impl FnMut(&Path, &mut dyn FnMut(&[u8])),
    ) -> Option<Font> {
        if self.embedded_entries == 0 {
            return None;
        }
        let base = self.executable_path.as_ref()?.parent()?;
        let enc = super::text_codec(encoding)?;
        let face = enc
            .decode(self.environment.get("FC_NAME")?)
            .0
            .replace('|', " ");
        let requested = face_key(&face);
        if requested.is_empty() {
            return None;
        }

        let mut paths = Vec::new();
        let entries = fs::read_dir(base).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                paths.push(path);
            } else if path.is_dir()
                && font_directory(&entry.file_name().to_string_lossy().to_lowercase())
            {
                if let Ok(files) = fs::read_dir(path) {
                    paths.extend(
                        files
                            .flatten()
                            .map(|entry| entry.path())
                            .filter(|file| file.is_file()),
                    );
                }
            }
        }
        paths.sort();
        let mut best = 0;
        let mut selected = None;
        let mut packaged = None;
        for path in paths {
            let mut consider = |bytes: &[u8]| {
                for index in 0..ttf_parser::fonts_in_collection(bytes)
                    .unwrap_or(1)
                    .min(1024)
                {
                    let Ok(face) = Face::parse(bytes, index) else {
                        continue;
                    };
                    let score = face
                        .names()
                        .into_iter()
                        .filter(|n| {
                            matches!(
                                n.name_id,
                                name_id::FAMILY | name_id::FULL_NAME | name_id::TYPOGRAPHIC_FAMILY
                            )
                        })
                        .filter_map(|n| n.to_string())
                        .map(|name| face_match(&requested, &name))
                        .max()
                        .unwrap_or(0);
                    if score > best {
                        if let Ok(font) = Font::from_bytes(
                            bytes,
                            FontSettings {
                                collection_index: index,
                                ..FontSettings::default()
                            },
                        ) {
                            if self.font_patch.face.is_none() {
                                packaged = Some(super::font_patch::PackagedFace {
                                    family: requested.clone(),
                                    index, bytes: std::sync::Arc::from(bytes),
                                });
                            }
                            best = score;
                            selected = Some(font);
                        }
                    }
                }
            };
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            match ext.as_str() {
                "ttc" | "ttf" | "otf" => {
                    if fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_FONT_BYTES) {
                        if let Ok(bytes) = fs::read(&path) {
                            consider(&bytes);
                        }
                    }
                }
                "rar" | "7z" | "zip"
                    if font_directory(&path.file_stem()?.to_string_lossy().to_lowercase()) =>
                {
                    read_archive(&path, &mut consider);
                }
                _ => {}
            }
            if best == 2 {
                break;
            }
        }
        self.font_patch.packaged = packaged;
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::{face_key, face_match};
    #[test]
    fn edition_face_prefers_the_declared_family_over_its_fixed_pitch_variant() {
        assert_eq!(super::super::text_codec("CP932"), Some(encoding_rs::SHIFT_JIS));
        let requested = face_key("ＭＳ Ｐゴシック");
        assert_eq!(face_match(&requested, "ＭＳ Ｐゴシック"), 2);
        assert_eq!(face_match(&requested, "MS Gothic"), 1);
        assert_eq!(face_match(&requested, "WenQuanYi"), 0);
    }
}
