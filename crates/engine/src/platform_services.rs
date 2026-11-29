use crate::SystemTime;
use std::sync::OnceLock;
type MessageBoxFn = Box<dyn Fn(u32, &str) -> bool + Send + Sync>;
type SaveTimeFormatFn = Box<dyn Fn(SystemTime) -> Option<String> + Send + Sync>;
static MESSAGE_BOX: OnceLock<MessageBoxFn> = OnceLock::new();
static SAVE_TIME_FORMAT: OnceLock<SaveTimeFormatFn> = OnceLock::new();
static APP_NAME: OnceLock<String> = OnceLock::new();
static LICENSE_STATUS: OnceLock<fn(&[u8]) -> i32> = OnceLock::new();
pub fn install_license_provider(provider: fn(&[u8]) -> i32) { let _ = LICENSE_STATUS.set(provider); }
pub(crate) fn license_status(name: &[u8]) -> i32 { LICENSE_STATUS.get().map_or(1, |check| check(name)) }
pub struct DesktopServices {
    pub editor_paste: fn(bool),
    pub desktop_picture: fn(&std::path::Path, i32) -> i32,
    pub clipboard_revision: fn() -> i64,
    pub clipboard_read: fn() -> String,
    pub clipboard_write: fn(&str),
    pub font_families: fn(bool, u16) -> Vec<String>,
    pub font_path: fn(&str) -> Option<std::path::PathBuf>,
    pub display_modes: fn() -> Vec<(i32, i32, i32)>,
    pub desktop_size: fn() -> (i32, i32),
    pub double_click_ms: fn() -> u32,
    pub system_locale: fn() -> u32,
}
static DESKTOP: OnceLock<DesktopServices> = OnceLock::new();
pub fn install_desktop(services: DesktopServices) { let _ = DESKTOP.set(services); }
pub(crate) fn desktop() -> Option<&'static DesktopServices> { DESKTOP.get() }
pub fn install_message_box(show: Box<dyn Fn(&str) + Send + Sync>) {
    install_message_choice(Box::new(move |_, message| { show(message); false }));
}
pub fn install_message_choice(implementation: MessageBoxFn) {
    let _ = MESSAGE_BOX.set(implementation);
}
pub fn install_save_time_formatter(implementation: SaveTimeFormatFn) {
    let _ = SAVE_TIME_FORMAT.set(implementation);
}
pub fn install_app_name(name: impl Into<String>) {
    let _ = APP_NAME.set(name.into());
}
pub fn app_name() -> &'static str {
    APP_NAME.get().map(String::as_str).unwrap_or("owarusekai")
}
pub fn message_box(style: u32, text: &str) -> bool {
    match MESSAGE_BOX.get() {
        Some(show) => show(style, text),
        None => { eprintln!("[SYS] message_box {text:?}"); false }
    }
}
pub fn format_save_last_write_time(modified: SystemTime) -> Option<String> {
    let format = SAVE_TIME_FORMAT.get()?;
    format(modified)
}

/// The desktop embedding supplies a hinted monochrome rasterizer. The font
/// bytes must stay alive until the matching close call.
pub type OpenCellFace = unsafe extern "C" fn(*const u8, usize, u32, i32, i32, bool, bool, *mut std::ffi::c_void) -> *mut std::ffi::c_void;
pub type RenderCell = unsafe extern "C" fn(*mut std::ffi::c_void, u32, i32, *mut u8, usize) -> i32;
pub type CloseCellFace = unsafe extern "C" fn(*mut std::ffi::c_void);
pub struct CellServices { pub open: OpenCellFace, pub render: RenderCell, pub close: CloseCellFace }
static CELLS: OnceLock<CellServices> = OnceLock::new();
pub fn install_cells(services: CellServices) { let _ = CELLS.set(services); }
pub(crate) fn cells() -> Option<&'static CellServices> { CELLS.get() }
