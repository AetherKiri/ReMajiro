use std::time::SystemTime;
#[cfg(feature = "windowing")]
use winit::window::WindowAttributes;
#[cfg(windows)]
mod license;
pub fn install() {
    #[cfg(target_os = "macos")]
    engine::platform_services::install_desktop(macos::services());
    #[cfg(windows)]
    {
        engine::platform_services::install_message_choice(Box::new(message_box));
        engine::platform_services::install_license_provider(license::status);
    }
    #[cfg(any(unix, windows))]
    engine::platform_services::install_save_time_formatter(Box::new(format_last_write_time));
}
#[cfg(target_os = "macos")]
mod macos {
    use core_foundation_sys::{base::CFRelease, locale::*};
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;

    fn display_modes() -> Vec<(i32, i32, i32)> {
        use core_foundation::{
            array::{CFArray, CFArrayRef},
            base::{CFType, CFTypeRef, TCFType},
            dictionary::CFDictionaryRef,
        };
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGMainDisplayID() -> u32;
            fn CGDisplayCopyAllDisplayModes(display: u32, options: CFDictionaryRef) -> CFArrayRef;
            fn CGDisplayModeGetWidth(mode: CFTypeRef) -> usize;
            fn CGDisplayModeGetHeight(mode: CFTypeRef) -> usize;
            fn CGDisplayModeGetRefreshRate(mode: CFTypeRef) -> f64;
        }
        let raw = unsafe { CGDisplayCopyAllDisplayModes(CGMainDisplayID(), std::ptr::null()) };
        if raw.is_null() { return Vec::new(); }
        let modes: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(raw) };
        // The array owns each mode. Read its fields while the array is alive.
        let mut sizes: Vec<_> = modes.iter().map(|mode| unsafe {
            let mode = mode.as_CFTypeRef();
            (CGDisplayModeGetWidth(mode) as i32, CGDisplayModeGetHeight(mode) as i32,
             CGDisplayModeGetRefreshRate(mode).round() as i32)
        }).collect();
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    }

    pub(super) fn services() -> engine::platform_services::DesktopServices {
        engine::platform_services::DesktopServices {
            editor_paste: |paste| {
                extern "C" { fn mj_editor_paste(paste: bool); }
                unsafe { mj_editor_paste(paste) };
            },
            desktop_picture: |path, mode| {
                use std::os::unix::ffi::OsStrExt;
                extern "C" { fn mj_desktop_picture(path: *const std::ffi::c_char, mode: i32) -> i32; }
                std::ffi::CString::new(path.as_os_str().as_bytes())
                    .map_or(1, |path| unsafe { mj_desktop_picture(path.as_ptr(), mode) })
            },
            clipboard_revision: || unsafe { NSPasteboard::generalPasteboard().changeCount() as i64 },
            clipboard_read: || unsafe {
                NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeString)
                    .map(|s| s.to_string()).unwrap_or_default()
            },
            clipboard_write: |text| unsafe {
                let board = NSPasteboard::generalPasteboard();
                board.clearContents();
                board.setString_forType(&NSString::from_str(text), NSPasteboardTypeString);
            },
            font_families: crate::fonts_macos::families,
            font_path: crate::fonts_macos::path,
            display_modes,
            desktop_size: || {
                #[link(name = "CoreGraphics", kind = "framework")]
                extern "C" {
                    fn CGMainDisplayID() -> u32;
                    fn CGDisplayPixelsWide(display: u32) -> usize;
                    fn CGDisplayPixelsHigh(display: u32) -> usize;
                }
                unsafe {
                    let display = CGMainDisplayID();
                    (CGDisplayPixelsWide(display) as i32, CGDisplayPixelsHigh(display) as i32)
                }
            },
            double_click_ms: || unsafe { (objc2_app_kit::NSEvent::doubleClickInterval() * 1000.0).round() as u32 },
            system_locale: || unsafe {
                let locale = CFLocaleCopyCurrent();
                if locale.is_null() { return 0; }
                let code = CFLocaleGetWindowsLocaleCodeFromLocaleIdentifier(CFLocaleGetIdentifier(locale));
                CFRelease(locale.cast());
                code
            },
        }
    }
}
#[cfg(unix)]
fn format_last_write_time(modified: SystemTime) -> Option<String> {
    let secs: libc::time_t = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs().try_into().ok()?;
    let mut result = std::mem::MaybeUninit::<libc::tm>::uninit();
    let local = unsafe {
        if libc::localtime_r(&secs, result.as_mut_ptr()).is_null() { return None; }
        result.assume_init()
    };
    Some(format!("{:02}/{:02}/{:02} {:02}:{:02}:{:02}",
        (local.tm_year + 1900) % 100, local.tm_mon + 1, local.tm_mday, local.tm_hour, local.tm_min, local.tm_sec))
}
#[cfg(windows)]
fn message_box(style: u32, text: &str) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, SetForegroundWindow, IDYES, IDOK, IDRETRY,
    };
    let mut text_wide = text.encode_utf16().collect::<Vec<_>>();
    text_wide.push(0);
    let mut caption = engine::platform_services::app_name()
        .encode_utf16()
        .collect::<Vec<_>>();
    caption.push(0);
    unsafe {
        let owner = GetActiveWindow();
        if !owner.is_null() {
            SetForegroundWindow(owner);
        }
        matches!(MessageBoxW(owner, text_wide.as_ptr(), caption.as_ptr(), style), IDYES | IDOK | IDRETRY)
    }
}
#[cfg(windows)]
fn format_last_write_time(modified: SystemTime) -> Option<String> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows_sys::Win32::System::Time::FileTimeToSystemTime;
    let since_epoch = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    let ticks = (since_epoch.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut system = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe {
        if FileTimeToLocalFileTime(&utc, &mut local) == 0
            || FileTimeToSystemTime(&local, &mut system) == 0
        {
            return None;
        }
    }
    Some(
        format!(
            "{:02}/{:02}/{:02} {:02}:{:02}:{:02}", system.wYear % 100, system.wMonth,
            system.wDay, system.wHour, system.wMinute, system.wSecond
        ),
    )
}
#[cfg(all(feature = "windowing", windows))]
pub fn with_application_icon(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    match winit::window::Icon::from_resource(1, None) {
        Ok(icon) => {
            attributes.with_window_icon(Some(icon.clone())).with_taskbar_icon(Some(icon))
        }
        Err(error) => {
            eprintln!("[WINDOW] no embedded icon resource, using default: {error}");
            attributes
        }
    }
}
#[cfg(all(feature = "windowing", not(windows)))]
pub fn with_application_icon(attributes: WindowAttributes) -> WindowAttributes {
    attributes
}
pub fn install_panic_reporting() {
    #[cfg(all(windows, not(debug_assertions)))]
    std::panic::set_hook(
        Box::new(|info| {
            report_startup_error(
                &format!("The game terminated unexpectedly:\n\n{info}"),
            );
        }),
    );
}
pub fn report_startup_error(message: &str) {
    append_error_log(message);
    #[cfg(all(windows, not(debug_assertions)))]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONERROR, MB_OK,
        };
        let text = message.encode_utf16().chain(std::iter::once(0)).collect::<Vec<_>>();
        let title = format!("{} startup error", engine::platform_services::app_name())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(any(not(windows), debug_assertions))]
    eprintln!("{message}");
}
pub fn report_cli_output(message: &str) {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
        let text = message.encode_utf16().chain(std::iter::once(0)).collect::<Vec<_>>();
        let title = engine::platform_services::app_name()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK);
        }
    }
    #[cfg(any(not(windows), debug_assertions))]
    print!("{message}");
}
fn append_error_log(message: &str) {
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            let log_path = directory
                .join(format!("{}-error.log", engine::platform_services::app_name()));
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
            {
                use std::io::Write;
                let _ = writeln!(log, "{message}\n");
            }
        }
    }
}
