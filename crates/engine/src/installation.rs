use crate::{profile::GameProfile, Vfs};
use formats::{archive::ArcIndex, pe::string_resource, save::SavLayout, script::MjoFile};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

mod edition_font;
mod font_patch;
pub use font_patch::FontPatch;
pub(crate) mod line_script;
mod license;
pub use license::LicenseService;

pub(crate) fn text_codec(name: &str) -> Option<&'static encoding_rs::Encoding> {
    match name.to_ascii_uppercase().as_str() {
        "" | "CP932" => Some(encoding_rs::SHIFT_JIS),
        "CP949" => Some(encoding_rs::EUC_KR),
        _ => encoding_rs::Encoding::for_label(name.as_bytes()),
    }
}

fn parse_environment(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut environment = HashMap::new();
    for line in bytes.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.starts_with(b"//") {
            continue;
        }
        let Some(end) = line.iter().position(u8::is_ascii_whitespace) else {
            continue;
        };
        let Ok(key) = std::str::from_utf8(&line[..end]) else {
            continue;
        };
        let value = line[end..].trim_ascii();
        // A comment may follow a value. Spaces inside titles, labels and paths
        // belong to the field, including the text used to detect its code page.
        let end = value
            .windows(2)
            .enumerate()
            .find_map(|(i, pair)| {
                (pair == b"//" && (i == 0 || value[i - 1].is_ascii_whitespace())).then_some(i)
            })
            .unwrap_or(value.len());
        let value = value[..end].trim_ascii_end();
        if !value.is_empty() {
            environment.insert(key.to_owned(), value.to_vec());
        }
    }
    environment
}

fn gbk_title(raw: &[u8]) -> bool {
    let (title, invalid) = encoding_rs::GBK.decode_without_bom_handling(raw);
    if title.contains("中文") || title.contains("汉化") {
        return true;
    }
    // A plain update.arc may translate just TITLEBAR, leaving APPNAME in
    // Japanese. Both codecs accept many kanji, so keep CP932 when ambiguous.
    !invalid
        && title.chars().filter(|c| ('一'..='\u{9fff}').contains(c)).nth(1).is_some()
        && encoding_rs::SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(raw)
            .is_none()
}

pub struct Installation {
    pub executable_path: Option<PathBuf>,
    pub executable_name: String,
    pub license_service: LicenseService,
    pub embedded_entries: usize,
    pub font_patch: FontPatch,
    pub vfs: Vfs,
    pub profile: GameProfile,
    pub menu: Vec<formats::menu::MenuItem>,
    pub dialogs: HashMap<String, formats::dialog::Dialog>,
    pub environment: HashMap<String, Vec<u8>>,
}
impl Installation {
    pub fn text_encoding(&self, _root: &Path) -> &'static str {
        if self.vfs.line_scripts.as_ref().is_some_and(|pack| pack.localized) { return "GBK"; }
        if let Some(encoding) = self.font_patch.script_encoding {
            return encoding;
        }
        let translated = ["TITLEBAR", "APPNAME"]
            .iter()
            .filter_map(|key| self.environment.get(*key))
            .any(|raw| gbk_title(raw));
        if translated || self.vfs.localized_objects {
            "GBK"
        } else {
            "CP932"
        }
    }

    pub fn title(&self, encoding: &str) -> String {
        let encoding = if self.vfs.line_scripts.as_ref().is_some_and(|pack| pack.localized) {
            // The embedded environment is still the original Japanese resource.
            encoding_rs::SHIFT_JIS
        } else { text_codec(encoding).unwrap_or(encoding_rs::SHIFT_JIS) };
        self.environment
            .get("TITLEBAR")
            .map(|s| encoding.decode(s).0.replace('|', " "))
            .unwrap_or_default()
    }
}

impl Installation {
    pub fn probe(root: &Path) -> bool {
        let Some(scenario) = fs::read_dir(root).ok().and_then(|mut paths| {
            paths.find_map(|e| {
                e.ok()
                    .filter(|p| p.file_name().eq_ignore_ascii_case("scenario.arc"))
                    .map(|p| p.path())
            })
        }) else {
            return false;
        };
        ArcIndex::open(scenario)
            .ok()
            .and_then(|arc| arc.find("start.mjo"))
            .is_some_and(|bytes| MjoFile::parse(&bytes).is_ok())
    }

    pub fn open(root: &Path, executable: Option<&Path>) -> Result<Self, String> {
        let mut vfs = Vfs::installed(root)?;
        let mut candidates: Vec<PathBuf> = fs::read_dir(root)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("exe")))
            .collect();
        candidates.sort();
        let line_directory = line_script::directory(root);
        if line_directory.is_some() {
            if let Some(index) = candidates.iter().position(|path| {
                fs::metadata(path).is_ok_and(|f| f.is_file() && f.len() <= 64 * 1024 * 1024)
                    && fs::read(path).is_ok_and(|image| line_script::uses_reader(&image))
            }) {
                let localized = candidates.remove(index);
                candidates.insert(0, localized);
            }
        }
        if let Some(entry) =
            executable.filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("exe")))
        {
            candidates.insert(0, root.join(entry));
        }
        let mut layout = SavLayout::OWARUSEKAI;
        let mut executable_name = String::new();
        let mut license_service = LicenseService::default();
        let mut executable_path = None;
        let mut embedded_entries = 0;
        let mut font_patch = FontPatch::default();
        let mut dialogs = HashMap::new();
        let mut menus = HashMap::new();
        let mut config = "majiro.env".to_owned();
        for path in candidates {
            if !fs::metadata(&path).is_ok_and(|f| f.is_file() && f.len() <= 64 * 1024 * 1024) {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Some(version) = [SavLayout::RURI, SavLayout::FD, SavLayout::OWARUSEKAI]
                .into_iter()
                .find(|v| bytes.windows(v.magic.len()).any(|b| b == v.magic))
            else {
                continue;
            };
            let name = string_resource(&bytes, 1)
                .filter(|s| !s.is_empty() && !s.starts_with(' '))
                .unwrap_or_else(|| "majiro.env".into());
            if vfs.exists(&name) {
                config = name;
                layout = version;
                if let Some(directory) = &line_directory {
                    vfs.configure_line_scripts(directory, line_script::uses_reader(&bytes));
                }
                embedded_entries = vfs.mount_executable_volumes(&bytes, &path);
                if embedded_entries > 0 { font_patch = FontPatch::read(&bytes, root); }
                executable_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                font_patch.apply_longinus(root, &executable_name);
                executable_path = Some(path);
                license_service = LicenseService::from_image(&bytes);
                for name in ["MAJIRO_MAIN", "MAJIRO_MAIN_NEKO", "MAJIRO_MAIN_AKA_EXT", "MAJIRO_MAIN_AKA",
                             "MAJIRO_MAIN_STL", "MAJIRO_MAIN_10MILE", "MAJIRO_MAIN_NOCONFIG", "MAJIRO_MAIN_EXTRAMENU"] {
                    if let Some(menu) = formats::pe::menu_resource(&bytes, name) { menus.insert(name,menu); }
                }
                for name in ["ABOUTDIALOG", "USERSUPPORT", "SCREENOPTION", "SELFONT", "CONFIG_ALL", "SUB_SPEEDCONFIG", "SUB_VOLUMECONFIG",
                             "SUB_SCREENOPTION", "SUB_SCREENOPTION_HALFHD", "SUB_SELFONT",
                             "VOLUMECONFIG", "SPEEDCONFIG", "VOICE_SETUP", "LOADSAVE", "EXTRASETUP"] {
                    if let Some(dialog) = formats::pe::dialog_resource(&bytes, name) {
                        dialogs.insert(name.to_owned(), dialog);
                    }
                }
                break;
            }
        }
        let bytes = vfs
            .find(&config)
            .ok_or_else(|| format!("Majiro environment {config} is missing"))?;
        let environment = parse_environment(&bytes);
        let menu_name = [("NEKOMENU","MAJIRO_MAIN_NEKO"), ("AKAEXTMENU","MAJIRO_MAIN_AKA_EXT"),
            ("AKAMENU","MAJIRO_MAIN_AKA"), ("STLMENU","MAJIRO_MAIN_STL"), ("10MILEMENU","MAJIRO_MAIN_10MILE"),
            ("NOCONFIG","MAJIRO_MAIN_NOCONFIG"), ("USEEXTRASETUP","MAJIRO_MAIN_EXTRAMENU")]
            .into_iter().find(|(key,menu)| environment.get(*key).is_some_and(|n|n != b"0") && menus.contains_key(menu))
            .map_or("MAJIRO_MAIN",|(_,menu)|menu);
        let menu = menus.remove(menu_name).unwrap_or_default();
        let dimension = |key: &str| -> Result<u32, String> {
            environment
                .get(key)
                .and_then(|b| std::str::from_utf8(b).ok())
                .and_then(|s| s.parse().ok())
                .filter(|v| (1..=8192).contains(v))
                .ok_or_else(|| format!("Invalid {key} in {config}"))
        };
        let profile = GameProfile {
            internal_w: dimension("CLIENT_WIDTH")?,
            internal_h: dimension("CLIENT_HEIGHT")?,
            sav: layout,
            preload_scripts: &[],
            gameplay_flags: None,
            default_rct_key_hash: 0,
            bin_name: "majiro",
            title: "Majiro",
            arc_priority: None,
            entry_script: "start",
            entry_label: "$init@GLOBAL",
            hot_reset_hash: 0x3857_9896,
        };
        Ok(Self {
            vfs,
            executable_name,
            executable_path,
            license_service,
            embedded_entries,
            font_patch,
            dialogs,
            menu,
            profile,
            environment,
        })
    }
}

#[cfg(test)]
mod environment_tests {
    use super::*;

    #[test]
    fn ambiguous_or_damaged_titles_do_not_select_gbk() {
        assert!(!gbk_title(b"Example"));
        // Both codecs can decode these two characters without errors.
        assert!(!gbk_title(&encoding_rs::GBK.encode("你好").0));
        assert!(!gbk_title(&encoding_rs::GBK.encode("版").0));
        assert!(!gbk_title(b"\xff\xff"));
        assert!(gbk_title(&encoding_rs::GBK.encode("中文").0));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn unmarked_update_can_translate_the_title_but_leave_the_app_name_in_japanese() {
        let tmp = tempfile::tempdir().unwrap();
        let update = tmp.path().join("update");
        fs::create_dir(&update).unwrap();
        let title = "片羽重制版(カタハネ|-An'|call|Belle-)";
        let original = encoding_rs::SHIFT_JIS.encode("カタハネ|―An'|call|Belle―").0;
        let mut env = b"CLIENT_WIDTH 1280\nCLIENT_HEIGHT 720\nTITLEBAR ".to_vec();
        let prefix = env.len();
        env.extend_from_slice(&encoding_rs::GBK.encode(title).0);
        env.extend_from_slice(b"\nAPPNAME ");
        env.extend_from_slice(&original);
        fs::write(update.join("majiro.env"), &env).unwrap();
        let install = Installation::open(tmp.path(), None).unwrap();
        let encoding = install.text_encoding(tmp.path());
        assert_eq!(encoding, "GBK");
        assert_eq!(install.title(encoding), title.replace('|', " "));

        // A Japanese environment in the same kind of update remains CP932.
        env.truncate(prefix);
        env.extend_from_slice(&original);
        fs::write(update.join("majiro.env"), env).unwrap();
        let install = Installation::open(tmp.path(), None).unwrap();
        assert_eq!(install.text_encoding(tmp.path()), "CP932");
    }

    #[test]
    fn environment_preserves_localized_titles_spaces_and_inline_urls() {
        let title = encoding_rs::GBK
            .encode("『Example Re:Collect』全线中文测试版")
            .0;
        let mut env = b"// TITLEBAR ignored\r\nTITLEBAR  ".to_vec();
        env.extend_from_slice(&title);
        env.extend_from_slice(b"\r\nVOICEVOL  850\t// max 1000\r\nHELP_FILE https://example.com/game notes.pdf\r\nUNUSED // note\r\n");
        let fields = parse_environment(&env);
        assert_eq!(&fields["TITLEBAR"], title.as_ref());
        assert_eq!(&fields["VOICEVOL"], b"850");
        assert_eq!(&fields["HELP_FILE"], b"https://example.com/game notes.pdf");
        assert!(!fields.contains_key("UNUSED"));
    }
}
