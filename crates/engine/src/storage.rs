use crate::SystemTime;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
pub trait SaveStore: Send + Sync {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn read_prefix(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        self.read(name).map(|bytes| bytes.map(|mut data| { data.truncate(limit); data }))
    }
    fn write(&self, name: &str, data: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str);
    fn copy(&self, src: &str, dst: &str) -> Result<(), String>;
    fn last_modified(&self, name: &str) -> Option<SystemTime>;
}
pub struct FsStore {
    root: PathBuf,
}
impl FsStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_atomic(path: &std::path::Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("save path has no parent directory")?;
    let mut draft = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    draft.write_all(data).and_then(|_| draft.as_file().sync_all()).map_err(|e| e.to_string())?;
    draft.persist(path).map(|_| ()).map_err(|e| e.error.to_string())
}
impl SaveStore for FsStore {
    fn read_prefix(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        use std::io::Read;
        match std::fs::File::open(self.path(name)) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(limit as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
                Ok(Some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(self.path(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
    fn write(&self, name: &str, data: &[u8]) -> Result<(), String> {
        if let Err(error) = std::fs::create_dir_all(&self.root) {
            return Err(format!("create {}: {}", self.root.display(), error));
        }
        #[cfg(not(target_arch = "wasm32"))]
        { write_atomic(&self.path(name), data) }
        #[cfg(target_arch = "wasm32")]
        { std::fs::write(self.path(name), data).map_err(|e| e.to_string()) }
    }
    fn delete(&self, name: &str) {
        if let Err(error) = std::fs::remove_file(self.path(name)) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("[STORAGE] failed to delete {}: {}", name, error);
            }
        }
    }
    fn copy(&self, src: &str, dst: &str) -> Result<(), String> {
        let bytes = std::fs::read(self.path(src)).map_err(|e| e.to_string())?;
        self.write(dst, &bytes)
    }
    fn last_modified(&self, name: &str) -> Option<SystemTime> {
        let modified = std::fs::metadata(self.path(name))
            .and_then(|metadata| metadata.modified())
            .ok()?;
        Some(native_system_time(modified))
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn native_system_time(value: std::time::SystemTime) -> SystemTime {
    value
}
#[cfg(target_arch = "wasm32")]
fn native_system_time(value: std::time::SystemTime) -> SystemTime {
    SystemTime::UNIX_EPOCH
        + value.duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}
struct MemoryEntry {
    data: Vec<u8>,
    modified: SystemTime,
}
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<BTreeMap<String, MemoryEntry>>,
}
impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn names(&self) -> Vec<String> {
        self.entries.lock().unwrap().keys().cloned().collect()
    }
}
impl SaveStore for MemoryStore {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.entries.lock().unwrap().get(name).map(|entry| entry.data.clone()))
    }
    fn write(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let modified = SystemTime::now();
        self.entries
            .lock()
            .unwrap()
            .insert(
                name.to_string(),
                MemoryEntry {
                    data: data.to_vec(),
                    modified,
                },
            );
        Ok(())
    }
    fn delete(&self, name: &str) {
        self.entries.lock().unwrap().remove(name);
    }
    fn copy(&self, src: &str, dst: &str) -> Result<(), String> {
        let mut entries = self.entries.lock().unwrap();
        let Some(source) = entries.get(src) else {
            return Err(format!("{src} does not exist"));
        };
        let entry = MemoryEntry {
            data: source.data.clone(),
            modified: source.modified,
        };
        entries.insert(dst.to_string(), entry);
        Ok(())
    }
    fn last_modified(&self, name: &str) -> Option<SystemTime> {
        self.entries.lock().unwrap().get(name).map(|entry| entry.modified)
    }
}

