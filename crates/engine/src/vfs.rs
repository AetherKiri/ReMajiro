use formats::archive::ArcIndex;
use formats::remote::RemoteReader;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
const VOLUME_SUFFIXES: [&str; 13] = [
    "12",
    "11",
    "10",
    "9",
    "8",
    "7",
    "6",
    "5",
    "4",
    "3",
    "2",
    "1",
    "",
];
#[derive(Default)]
struct ArchiveChanges {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    compiled_objects: HashMap<String, PathBuf>,
    mounted: Vec<ArcIndex>,
    released: std::collections::HashSet<String>,
    pictures: HashMap<String, PathBuf>,
    picture_dir: Option<PathBuf>,
}
pub struct Vfs {
    changes: std::sync::RwLock<ArchiveChanges>,
    pub(crate) localized_objects: bool,
    pub(crate) line_scripts: Option<crate::installation::line_script::LineScripts>,
    asset_dirs: Vec<PathBuf>,
    file_index: HashMap<String, PathBuf>,
    mem_files: HashMap<String, Arc<Vec<u8>>>,
    remote_files: HashMap<String, RemoteFile>,
    base_path: Option<PathBuf>,
    archives: Vec<ArcIndex>,
}
#[derive(Clone)]
struct RemoteFile {
    reader: Arc<dyn RemoteReader>,
    path: String,
    size: u64,
}
impl Vfs {
    pub(crate) fn set_picture_dir(&self, root: &Path) {
        let mut changes = self.changes.write().unwrap_or_else(|p| p.into_inner());
        changes.picture_dir = Some(root.to_owned());
        changes.pictures.clear();
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_file() {
                changes.pictures.insert(entry.file_name().to_string_lossy().to_lowercase(), path);
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn write_picture(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let filename = name.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).ok_or("empty picture name")?;
        if filename.contains(':') || filename == "." || filename == ".." { return Err("invalid picture name".into()); }
        let filename = if filename.contains('.') { filename.to_owned() } else { format!("{filename}.rct") };
        let mut changes = self.changes.write().unwrap_or_else(|p| p.into_inner());
        let root = changes.picture_dir.as_ref().ok_or("no writable picture directory")?;
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = root.join(&filename);
        crate::storage::write_atomic(&path, data)?;
        changes.pictures.insert(filename.to_lowercase(), path);
        Ok(())
    }
    /// Only mount active resource volumes. Backup, installer and save directories
    /// frequently contain files with the same names as the game's scripts.
    pub fn installed(root: &Path) -> Result<Self, String> {
        let mut vfs = Self::from_memory(Vec::new())?;
        vfs.base_path = Some(root.to_owned());
        let mut layers = Vec::new();
        let entries = std::fs::read_dir(root).map_err(|e| e.to_string())?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
            let dir = path.is_dir();
            let stem = if dir { &name } else { name.strip_suffix(".arc").unwrap_or("") };
            if stem.is_empty() || (dir && !stem.starts_with("update")) {
                continue;
            }
            let mut base = stem.trim_end_matches(|ch: char| ch.is_ascii_digit());
            let number = stem[base.len()..].parse::<i32>().unwrap_or(0);
            if stem.starts_with("update") { base = "update"; }
            let order = ["update", "fastdata", "scenario", "data", "slowdata", "stream", "voice"]
                .iter().position(|group| *group == base).unwrap_or(7);
            // Keep numbered Chinese patches above the original updates, then
            // prefer the newest volume within the same edition.
            let chs = stem.strip_prefix("update")
                .and_then(|tail| tail.strip_suffix("chs"))
                .map(|s| s.trim_end_matches('_'))
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
            let (tier, number) = if let Some(n) = chs {
                (0, n.parse::<i32>().unwrap_or(0))
            } else if base == "update" && stem[6..].chars().any(|c| !c.is_ascii_digit()) {
                (1, 0)
            } else {
                (2, number)
            };
            layers.push((order, tier, std::cmp::Reverse(number), !dir, name.clone(), path));
        }
        layers.sort();
        for (_, tier, _, file, _, path) in layers {
            let localized = tier == 0;
            if file {
                match ArcIndex::open(&path) {
                    Ok(index) => {
                        vfs.localized_objects |= localized && index.contains_scripts();
                        vfs.archives.push(index);
                    }
                    Err(error) if localized => eprintln!(
                        "[VFS] unavailable localized volume {}: {error}", path.display()
                    ),
                    Err(_) => (),
                }
            } else {
                for item in std::fs::read_dir(&path).map_err(|e| e.to_string())? {
                    let item = item.map_err(|e| e.to_string())?;
                    if !item.path().is_file() { continue; }
                    let name = item.file_name().to_string_lossy().to_lowercase();
                    if !vfs.archives.iter().any(|arc| arc.find_name(&name).is_some()) {
                        vfs.localized_objects |= localized && name.ends_with(".mjo");
                        vfs.file_index.entry(name).or_insert_with(|| item.path());
                    }
                }
            }
        }
        Ok(vfs)
    }
    pub(crate) fn configure_line_scripts(&mut self, directory: &Path, localized: bool) {
        self.line_scripts = Some(crate::installation::line_script::LineScripts { directory: directory.to_owned(), localized });
        if !localized { return; }
        // Loose update objects were unpacked under the Chinese Windows ACP.
        // Majiro still addresses archive resources by their Japanese names.
        let mut aliases = Vec::new();
        for path in self.file_index.values() {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue; };
            if name.is_ascii() || !name.to_ascii_lowercase().ends_with(".mjo") { continue; }
            let Some(original) = crate::installation::line_script::original_filename(name) else { continue; };
            if directory.join(&original).with_extension("txt").is_file() {
                aliases.push((original.to_lowercase(), path.clone()));
            }
        }
        for (name, path) in aliases { self.file_index.entry(name).or_insert(path); }
    }
    pub(crate) fn mount_executable_volumes(&mut self, image: &[u8], path: &Path) -> usize {
        let volumes = ArcIndex::embedded_volumes(image, path);
        let entries = volumes.iter().map(ArcIndex::entry_count).sum();
        self.archives.splice(..0, volumes);
        entries
    }
    pub fn change_archive(&self, filename: &str, register: bool) -> bool {
        let filename = filename.rsplit(['/', '\\']).next().unwrap_or_default();
        let Some(stem) = Path::new(filename).file_stem().and_then(|s| s.to_str()) else { return false; };
        let key = stem.to_ascii_lowercase();
        let mut changes = self.changes.write().unwrap_or_else(|p| p.into_inner());
        if !register {
            changes.mounted.retain(|a| !a.archive_stem().eq_ignore_ascii_case(stem));
            return changes.released.insert(key);
        }
        let released = changes.released.remove(&key);
        if changes.mounted.iter().chain(&self.archives).any(|a| a.archive_stem().eq_ignore_ascii_case(stem)) {
            return released;
        }
        let Some(path) = self.find_asset_path(&format!("{stem}.arc")) else { return false; };
        let Ok(archive) = ArcIndex::open(path) else { return false; };
        changes.mounted.insert(0, archive);
        true
    }
    pub fn new(asset_root: &Path, arc_dir: &Path) -> Self {
        let mut asset_dirs = Vec::new();
        let mut file_index = HashMap::new();
        if asset_root.is_dir() {
            asset_dirs.push(asset_root.to_path_buf());
            index_dir_recursive(asset_root, &mut file_index);
            eprintln!(
                "[VFS] indexed {} ({} files)", asset_root.display(), file_index.len()
            );
        }
        if arc_dir.is_dir() && !asset_dirs.iter().any(|dir| dir == arc_dir) {
            asset_dirs.push(arc_dir.to_path_buf());
            index_dir_recursive(arc_dir, &mut file_index);
            eprintln!(
                "[VFS] indexed loose ARC root {} ({} files total)", arc_dir.display(),
                file_index.len()
            );
        }
        let mut archives = Vec::new();
        if arc_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(arc_dir) {
                let mut arcs: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension()
                            .and_then(|extension| extension.to_str())
                            .is_some_and(|extension| {
                                extension.eq_ignore_ascii_case("arc")
                            })
                    })
                    .collect();
                arcs.sort();
                for arc_path in arcs {
                    match ArcIndex::open(&arc_path) {
                        Ok(idx) => {
                            eprintln!(
                                "[VFS] indexed {} ({} entries)", arc_path.display(), idx
                                .entry_count()
                            );
                            archives.push(idx);
                        }
                        Err(e) => {
                            eprintln!(
                                "[VFS] WARN: failed to index {}: {}", arc_path.display(), e
                            );
                        }
                    }
                }
            }
        }
        Self {
            localized_objects: false,
            line_scripts: None,
            asset_dirs,
            file_index,
            mem_files: HashMap::new(),
            remote_files: HashMap::new(),
            base_path: None,
            changes: Default::default(),
            archives,
        }
    }
    pub fn with_arc_priority(mut self, priority: &[&str]) -> Self {
        self.reorder_archives(priority);
        self
    }
    fn reorder_archives(&mut self, priority: &[&str]) {
        let mut ordered: Vec<ArcIndex> = Vec::with_capacity(self.archives.len());
        let mut remaining = std::mem::take(&mut self.archives);
        for prefix in priority {
            for suffix in VOLUME_SUFFIXES {
                let want = format!("{prefix}{suffix}");
                if let Some(pos) = remaining
                    .iter()
                    .position(|idx| idx.archive_stem().eq_ignore_ascii_case(&want))
                {
                    ordered.push(remaining.swap_remove(pos));
                }
            }
        }
        remaining.sort_by_key(|idx| idx.archive_stem().to_lowercase());
        ordered.append(&mut remaining);
        self.archives = ordered;
    }
    pub fn from_memory(entries: Vec<(String, Vec<u8>)>) -> Result<Self, String> {
        let mut vfs = Self {
            localized_objects: false,
            line_scripts: None,
            asset_dirs: Vec::new(),
            file_index: HashMap::new(),
            mem_files: HashMap::new(),
            remote_files: HashMap::new(),
            base_path: None,
            changes: Default::default(),
            archives: Vec::new(),
        };
        for (path, data) in entries {
            vfs.mount_memory(&path, data)?;
        }
        Ok(vfs)
    }
    pub fn from_remote(
        reader: Arc<dyn RemoteReader>,
        files: Vec<(String, u64)>,
    ) -> Result<Self, String> {
        let mut vfs = Self {
            localized_objects: false,
            line_scripts: None,
            asset_dirs: Vec::new(),
            file_index: HashMap::new(),
            mem_files: HashMap::new(),
            remote_files: HashMap::new(),
            base_path: None,
            changes: Default::default(),
            archives: Vec::new(),
        };
        let mut archives = Vec::new();
        for (path, size) in files {
            let normalized = path.replace('\\', "/");
            let bare = normalized
                .rsplit('/')
                .next()
                .unwrap_or(&normalized)
                .to_lowercase();
            if bare.ends_with(".arc") {
                let index = ArcIndex::from_remote(Arc::clone(&reader), &normalized)
                    .map_err(|error| {
                        format!("failed to index remote archive {normalized}: {error}")
                    })?;
                eprintln!(
                    "[VFS] indexed remote archive {} ({} entries)", normalized, index
                    .entry_count()
                );
                archives.push(index);
                continue;
            }
            eprintln!("[VFS] mounted remote file {}", normalized);
            let entry = RemoteFile {
                reader: Arc::clone(&reader),
                path: normalized.clone(),
                size,
            };
            vfs.remote_files.insert(normalized.to_lowercase(), entry.clone());
            vfs.remote_files.insert(bare, entry);
        }
        archives.sort_by_key(|index| index.archive_stem().to_lowercase());
        vfs.archives = archives;
        Ok(vfs)
    }
    pub fn mount_memory(&mut self, path: &str, data: Vec<u8>) -> Result<(), String> {
        let normalized = path.replace('\\', "/");
        let bare = normalized.rsplit('/').next().unwrap_or(&normalized).to_lowercase();
        if bare.ends_with(".arc") {
            let index = ArcIndex::from_memory(data)
                .map_err(|error| {
                    format!("failed to index memory archive {normalized}: {error}")
                })?;
            eprintln!(
                "[VFS] indexed memory archive {} ({} entries)", normalized, index
                .entry_count()
            );
            self.archives.push(index);
            return Ok(());
        }
        let data = Arc::new(data);
        eprintln!("[VFS] mounted memory file {}", normalized);
        self.mem_files.insert(normalized.to_lowercase(), Arc::clone(&data));
        self.mem_files.insert(bare, data);
        Ok(())
    }
    pub fn with_base_path(mut self, base: PathBuf) -> Self {
        self.base_path = Some(base);
        self
    }
    pub fn find(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(path) = self.find_path(name) {
            if let Ok(data) = std::fs::read(path) {
                return Some(data);
            }
        }
        if let Some(data) = self.mem_files.get(&name.to_lowercase()) {
            return Some(data.as_ref().clone());
        }
        if let Some(file) = self.remote_files.get(&name.to_lowercase()) {
            let size = u32::try_from(file.size).unwrap_or(u32::MAX);
            if let Ok(data) = file.reader.read_at(&file.path, 0, size) {
                return Some(data);
            }
        }
        let changes = self.changes.read().unwrap_or_else(|p| p.into_inner());
        for arc in changes.mounted.iter().chain(&self.archives) {
            if !changes.released.is_empty() && changes.released.contains(&arc.archive_stem().to_ascii_lowercase()) { continue; }
            if let Some(data) = arc.find(name) {
                return Some(data);
            }
        }
        None
    }
    /// Reference layout for localized objects that shadow the scenario archive.
    pub(crate) fn original_scenario(&self, name: &str) -> Option<Vec<u8>> {
        let changes = self.changes.read().unwrap_or_else(|p| p.into_inner());
        if changes.released.contains("scenario") { return None; }
        self.archives.iter()
            .find(|arc| arc.archive_stem().eq_ignore_ascii_case("scenario"))?
            .find(name)
    }
    pub(crate) fn installed_document(&self, name: &str) -> Option<PathBuf> {
        let root = self.base_path.as_ref()?.canonicalize().ok()?;
        if name.starts_with(['/', '\\']) || name.contains(':') { return None; }
        let mut path = root.clone();
        for part in name.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".") {
            if part == ".." { return None; }
            let exact = path.join(part);
            path = if exact.exists() {
                exact
            } else {
                let folded = part.to_lowercase();
                std::fs::read_dir(&path).ok()?.flatten()
                    .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == folded)?.path()
            };
        }
        let path = path.canonicalize().ok()?;
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let document = matches!(extension.as_str(), "txt" | "htm" | "html" | "pdf" | "rtf" | "hlp" | "chm");
        (path.starts_with(root) && path.is_file() && document).then_some(path)
    }
    pub fn find_path(&self, name: &str) -> Option<PathBuf> {
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if name.to_ascii_lowercase().ends_with(".mjo") {
            let changes = self.changes.read().unwrap_or_else(|p| p.into_inner());
            if let Some(path) = changes.compiled_objects.get(&name.to_lowercase()) {
                return Some(path.clone());
            }
        }
        if let Some(path) = self.changes.read().unwrap_or_else(|p| p.into_inner()).pictures.get(&name.to_lowercase()) {
            return Some(path.clone());
        }
        self.find_asset_path(name)
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) fn source_file(&self, name: &str) -> Option<(PathBuf, PathBuf)> {
        let root = self.base_path.as_ref()?.canonicalize().ok()?;
        let candidate = self.find_asset_path(name)?.canonicalize().ok()?;
        candidate.starts_with(&root).then_some((root, candidate))
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) fn register_compiled_object(&self, name: &str, path: PathBuf) {
        self.changes.write().unwrap_or_else(|p| p.into_inner())
            .compiled_objects.insert(name.to_lowercase(), path);
    }
    fn find_asset_path(&self, name: &str) -> Option<PathBuf> {
        if name.starts_with('\\') || name.starts_with('/') || name.contains(':')
            || name.split(['/', '\\']).any(|s| s == "..") {
            return None;
        }
        let normalized = name.replace('\\', "/");
        let name = normalized.as_str();
        if name.contains('/') || name.contains('\\') {
            for dir in &self.asset_dirs {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        if let Some(base) = &self.base_path {
            let candidate = base.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let name_lower = name.to_lowercase();
        let bare = name_lower.rsplit(['/', '\\']).next().unwrap_or(&name_lower);
        if let Some(path) = self.file_index.get(bare) {
            return path.is_file().then(|| path.clone());
        }
        None
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn find_remote_path(&self, name: &str) -> Option<String> {
        let name_lower = name.to_lowercase();
        if let Some(file) = self.remote_files.get(&name_lower) {
            return Some(file.path.clone());
        }
        let bare = name_lower.rsplit(['/', '\\']).next().unwrap_or(&name_lower);
        self.remote_files.get(bare).map(|file| file.path.clone())
    }
    pub fn exists(&self, name: &str) -> bool {
        if self.find_path(name).is_some() {
            return true;
        }
        if self.mem_files.contains_key(&name.to_lowercase()) {
            return true;
        }
        if self.remote_files.contains_key(&name.to_lowercase()) {
            return true;
        }
        let changes = self.changes.read().unwrap_or_else(|p| p.into_inner());
        for arc in changes.mounted.iter().chain(&self.archives) {
            if !changes.released.is_empty() && changes.released.contains(&arc.archive_stem().to_ascii_lowercase()) { continue; }
            if arc.find_name(name).is_some() {
                return true;
            }
        }
        false
    }
}
fn index_dir_recursive(dir: &Path, index: &mut HashMap<String, PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if dir_contains_patch_manifest(&path) {
                eprintln!(
                    "[VFS] skipping patch directory {} (presentation patches stay outside the game VFS)",
                    path.display()
                );
                continue;
            }
            index_dir_recursive(&path, index);
        } else if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            index.entry(fname.to_lowercase()).or_insert(path);
        }
    }
}
fn dir_contains_patch_manifest(dir: &Path) -> bool {
    dir.join("patch.toml").is_file()
}


#[cfg(all(test, not(target_arch = "wasm32")))]
mod installed_tests {
    use super::*;

    fn volume(name: &[u8], content: &[u8]) -> Vec<u8> {
        let mut bytes = b"MajiroArcV1.000\0".to_vec();
        let data = 44 + name.len() as u32;
        for value in [1, 44, data, 0, data, 0, data + content.len() as u32] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(name);
        bytes.extend(content);
        bytes
    }

    #[test]
    fn only_mounted_chinese_scripts_change_the_default_codec() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let script = b"start.mjo\0";
        std::fs::write(root.join("update3.arc"), volume(script, b"original")).unwrap();
        std::fs::write(root.join("update1_chs.arc"), [255; 28]).unwrap();
        std::fs::write(root.join("update2_chs.arc"), volume(b"menu.rct\0", b"menu")).unwrap();
        let vfs = Vfs::installed(root).unwrap();
        assert!(!vfs.localized_objects);
        assert_eq!(vfs.find("start.mjo").unwrap(), b"original");
        assert_eq!(vfs.find("menu.rct").unwrap(), b"menu");

        std::fs::write(root.join("update1_chs.arc"), volume(script, b"translated")).unwrap();
        let vfs = Vfs::installed(root).unwrap();
        assert!(vfs.localized_objects);
        assert_eq!(vfs.find("start.mjo").unwrap(), b"translated");
        let patch = root.join("Update10_CHS");
        std::fs::create_dir(&patch).unwrap();
        std::fs::write(patch.join("START.MJO"), b"revised").unwrap();
        let vfs = Vfs::installed(root).unwrap();
        assert!(vfs.localized_objects);
        assert_eq!(vfs.find("start.mjo").unwrap(), b"revised");
    }
}
