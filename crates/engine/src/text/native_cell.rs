use crate::{
    installation::FontPatch,
    platform_services::{self, CellServices},
};
use formats::font_cache::FontCache;
use std::{collections::HashMap, path::Path, ptr::NonNull, sync::Arc};

struct Face {
    handle: NonNull<std::ffi::c_void>,
    api: &'static CellServices,
    // FreeType's memory face borrows this allocation.
    _font: Arc<[u8]>,
}

impl Drop for Face {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle.as_ptr()) };
    }
}

#[cfg(windows)]
use std::path::PathBuf;

pub(super) struct NativeFace {
    primary: Face,
    double_byte_cells: bool,
    linked: Vec<Face>,
    max_area: usize,
    cells: HashMap<(char, bool), (usize, Arc<[u8]>)>,
}

fn normalized(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

impl Face {
    fn load(
        path: &Path,
        family: Option<&str>,
        cache: &FontCache,
        heavy: bool,
        metrics: Option<&Face>,
        api: &'static CellServices,
    ) -> Option<Self> {
        if std::fs::metadata(path).ok()?.len() > 128 * 1024 * 1024 {
            return None;
        }
        let bytes: Arc<[u8]> = std::fs::read(path).ok()?.into();
        let wanted = family.map(normalized);
        for index in 0..ttf_parser::fonts_in_collection(&bytes)
            .unwrap_or(1)
            .min(128)
        {
            let Ok(face) = ttf_parser::Face::parse(&bytes, index) else {
                continue;
            };
            if let Some(wanted) = &wanted {
                if !face
                    .names()
                    .into_iter()
                    .filter(|n| matches!(n.name_id, 1 | 4 | 16))
                    .filter_map(|n| n.to_string())
                    .any(|n| normalized(&n) == *wanted)
                {
                    continue;
                }
            }
            if let Some(face) = Self::from_bytes(bytes.clone(), index, cache, heavy, metrics, api) {
                return Some(face);
            }
        }
        None
    }

    fn from_bytes(
        bytes: Arc<[u8]>,
        index: u32,
        cache: &FontCache,
        heavy: bool,
        metrics: Option<&Face>,
        api: &'static CellServices,
    ) -> Option<Self> {
        let handle = unsafe {
            (api.open)(
                bytes.as_ptr(),
                bytes.len(),
                index,
                cache.width as i32,
                cache.height as i32,
                heavy,
                cache.proportional,
                metrics.map_or(std::ptr::null_mut(), |p| p.handle.as_ptr()),
            )
        };
        Some(Self {
            handle: NonNull::new(handle)?,
            api,
            _font: bytes,
        })
    }
    fn render(&self, ch: char, source_width: i32, bytes: &mut [u8]) -> Option<usize> {
        let width = unsafe {
            (self.api.render)(
                self.handle.as_ptr(),
                ch as u32,
                source_width,
                bytes.as_mut_ptr(),
                bytes.len(),
            )
        };
        usize::try_from(width).ok().filter(|&v| v > 0)
    }
}

impl NativeFace {
    pub fn open(
        cache: &FontCache,
        enc: &'static encoding_rs::Encoding,
        primary: Option<&Path>,
        patch: &FontPatch,
    ) -> Option<Self> {
        let api = platform_services::cells()?;
        let raw = enc.decode(cache.face()).0;
        let name = patch.face.as_deref().unwrap_or(&raw);
        let system = platform_services::desktop();
        let heavy = !cache.antialiased
            && (raw.contains("明朝") || raw.to_ascii_lowercase().contains("mincho"));
        let mut paths = patch
            .resources
            .iter()
            .map(|p| (p.clone(), Some(name)))
            .collect::<Vec<_>>();
        if let Some(path) = primary {
            paths.push((path.to_owned(), Some(name)));
        }
        if let Some(os) = system {
            if let Some(path) = (os.font_path)(name) {
                paths.push((path, Some(name)));
            }
            #[cfg(target_os = "macos")]
            {
                let fallback = if patch.charset == Some(0) {
                    "Arial"
                } else {
                    "Arial Unicode MS"
                };
                if let Some(path) = (os.font_path)(fallback) {
                    paths.push((path, Some(fallback)));
                }
            }
        }
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("WINDIR") {
            let root = PathBuf::from(root).join("Fonts");
            for file in ["msgothic.ttc", "msmincho.ttc", "simhei.ttf", "simsun.ttc"] {
                paths.push((root.join(file), Some(name)));
            }
            paths.push((
                root.join(if patch.charset == Some(0) {
                    "arial.ttf"
                } else {
                    "arialuni.ttf"
                }),
                None,
            ));
        }
        let primary = patch
            .packaged
            .as_ref()
            .filter(|p| p.family == normalized(name))
            .and_then(|p| Face::from_bytes(p.bytes.clone(), p.index, cache, heavy, None, api))
            .or_else(|| {
                paths
                    .into_iter()
                    .find_map(|(path, name)| Face::load(&path, name, cache, heavy, None, api))
            })?;
        // A GDI linked face uses the selected font's em size and baseline.
        // Simplified Chinese glyphs can be provided by a separate family.
        #[cfg(not(any(target_os = "macos", windows)))]
        let linked = Vec::new();
        #[cfg(any(target_os = "macos", windows))]
        let mut linked = Vec::new();
        #[cfg(any(target_os = "macos", windows))]
        if patch.charset == Some(0) {
            #[cfg(target_os = "macos")]
            if let Some(os) = system {
                if let Some(chinese) = (os.font_path)("Hiragino Sans GB")
                    .and_then(|p| Face::load(&p, None, cache, heavy, Some(&primary), api))
                {
                    linked.push(chinese);
                }
                let family = "Ume UI Gothic";
                let child = (os.font_path)(family)
                    .and_then(|p|Face::load(&p,Some(family),cache,heavy,Some(&primary),api))
                    .or_else(|| {
                        // Wine's Japanese linked font can be installed privately
                        // inside CrossOver and is then absent from the CoreText family list.
                        let relative = "CrossOver.app/Contents/SharedSupport/CrossOver/share/wine/fonts/ume-ui-gothic.ttf";
                        let applications = std::iter::once(std::path::PathBuf::from("/Applications"))
                            .chain(std::env::var_os("HOME").map(|h|Path::new(&h).join("Applications")));
                        applications.filter_map(|p| Face::load(&p.join(relative),Some(family),cache,heavy,Some(&primary),api)).next()
                    })
                    .or_else(|| (os.font_path)("HiraginoSans-W3").and_then(|p|
                        Face::load(&p,None,cache,heavy,Some(&primary),api)));
                linked.extend(child);
            }
            #[cfg(windows)]
            if let Some(dir) = std::env::var_os("WINDIR") {
                for child in ["simsun.ttc", "msgothic.ttc"] {
                    let path = Path::new(&dir).join("Fonts").join(child);
                    linked.extend(Face::load(&path, None, cache, heavy, Some(&primary), api));
                }
            }
        }
        let max_area = (cache.width as usize + 16)
            .checked_mul(cache.height as usize / 4)?
            .min(4 * 1024 * 1024);
        Some(Self {
            primary,
            double_byte_cells: patch.charset == Some(0),
            linked,
            max_area,
            cells: HashMap::new(),
        })
    }
    pub fn cell(&mut self, ch: char, narrow: bool, height: usize) -> Option<(usize, Arc<[u8]>)> {
        let key = (ch, narrow);
        if let Some(cell) = self.cells.get(&key) {
            return Some(cell.clone());
        }
        let mut bytes = vec![0; self.max_area];
        let source_width = if narrow {
            1
        } else if self.double_byte_cells {
            2
        } else {
            0
        };
        let width = self
            .primary
            .render(ch, source_width, &mut bytes)
            .or_else(|| {
                self.linked
                    .iter()
                    .find_map(|face| face.render(ch, source_width, &mut bytes))
            })?;
        bytes.truncate(width.checked_mul(height).filter(|&n| n <= bytes.len())?);
        let cell = (width, Arc::from(bytes));
        if self.cells.len() >= 1024 {
            self.cells.clear();
        }
        self.cells.insert(key, cell.clone());
        Some(cell)
    }
}
