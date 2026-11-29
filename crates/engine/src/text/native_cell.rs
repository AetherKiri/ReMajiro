use crate::platform_services::{self, CellServices};
use formats::font_cache::FontCache;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::Arc,
};

pub(super) struct NativeFace {
    handle: NonNull<std::ffi::c_void>,
    api: &'static CellServices,
    // FreeType's memory face borrows this allocation.
    _font: Vec<u8>,
    max_area: usize,
    cells: HashMap<char, (usize, Arc<[u8]>)>,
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

impl NativeFace {
    pub fn open(
        cache: &FontCache,
        enc: &'static encoding_rs::Encoding,
        primary: Option<&Path>,
    ) -> Option<Self> {
        let api = platform_services::cells()?;
        let name = enc.decode(cache.face()).0;
        let wanted = normalized(&name);
        let system = platform_services::desktop();
        let mut paths: Vec<(PathBuf, bool)> = Vec::new();
        if let Some(path) = primary {
            paths.push((path.to_owned(), false));
        }
        if let Some(os) = system {
            if let Some(path) = (os.font_path)(&name) {
                paths.push((path, false));
            }
            #[cfg(target_os = "macos")]
            if let Some(path) = (os.font_path)("Arial Unicode MS") {
                paths.push((path, true));
            }
        }
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("WINDIR") {
            for file in ["msgothic.ttc", "msmincho.ttc", "simsun.ttc", "arialuni.ttf"] {
                paths.push((
                    PathBuf::from(&root).join("Fonts").join(file),
                    file == "arialuni.ttf",
                ));
            }
        }
        let heavy = !cache.antialiased
            && (name.contains("明朝") || name.to_ascii_lowercase().contains("mincho"));
        for (path, fallback) in paths {
            if !std::fs::metadata(&path).is_ok_and(|f| f.len() <= 128 * 1024 * 1024) {
                continue;
            }
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            for index in 0..ttf_parser::fonts_in_collection(&bytes)
                .unwrap_or(1)
                .min(128)
            {
                let Ok(face) = ttf_parser::Face::parse(&bytes, index) else {
                    continue;
                };
                if !fallback
                    && !face
                        .names()
                        .into_iter()
                        .filter(|n| matches!(n.name_id, 1 | 4 | 16))
                        .filter_map(|n| n.to_string())
                        .any(|n| normalized(&n) == wanted)
                {
                    continue;
                }
                let handle = unsafe {
                    (api.open)(
                        bytes.as_ptr(),
                        bytes.len(),
                        index,
                        cache.width as i32,
                        cache.height as i32,
                        heavy,
                    )
                };
                if let Some(handle) = NonNull::new(handle) {
                    let cap = (cache.width as usize + 16)
                        .checked_mul(cache.height as usize / 4)?
                        .min(4 * 1024 * 1024);
                    return Some(Self {
                        handle,
                        api,
                        _font: bytes,
                        max_area: cap,
                        cells: HashMap::new(),
                    });
                }
            }
        }
        None
    }

    pub fn cell(&mut self, ch: char, height: usize) -> Option<(usize, Arc<[u8]>)> {
        if let Some(cell) = self.cells.get(&ch) {
            return Some(cell.clone());
        }
        let mut bytes = vec![0; self.max_area];
        let width = unsafe {
            (self.api.render)(
                self.handle.as_ptr(),
                ch as u32,
                bytes.as_mut_ptr(),
                bytes.len(),
            )
        };
        let width = usize::try_from(width)
            .ok()
            .filter(|w| *w > 0 && w.checked_mul(height).is_some_and(|n| n <= bytes.len()))?;
        bytes.truncate(width * height);
        let cell = (width, Arc::<[u8]>::from(bytes));
        if self.cells.len() >= 1024 {
            self.cells.clear();
        }
        self.cells.insert(ch, cell.clone());
        Some(cell)
    }
}

impl Drop for NativeFace {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle.as_ptr()) };
    }
}
