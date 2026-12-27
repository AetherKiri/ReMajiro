use super::{EmbeddedGame, Installation};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    ptr, slice,
};
use vm::host::{Input, PointerButton};

type Result<T> = std::result::Result<T, String>;

/// # Safety
/// The host must retain the JavaVM and global Application reference for the
/// process lifetime. Call before opening the first session that uses CPAL.
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn mj_initialize_android(vm: *mut c_void, application: *mut c_void) -> bool {
    static INIT: std::sync::Once = std::sync::Once::new();
    if vm.is_null() || application.is_null() {
        return false;
    }
    catch_unwind(|| {
        INIT.call_once(|| unsafe {
            ndk_context::initialize_android_context(vm, application);
        });
    })
    .is_ok()
}

unsafe fn string<'a>(value: *const c_char) -> Result<&'a str> {
    if value.is_null() {
        return Err("missing UTF-8 argument".into());
    }
    CStr::from_ptr(value).to_str().map_err(|e| e.to_string())
}
unsafe fn copy(text: &str, dst: *mut c_char, cap: usize) {
    if cap == 0 || dst.is_null() {
        return;
    }
    let n = text.len().min(cap - 1);
    ptr::copy_nonoverlapping(text.as_ptr(), dst.cast(), n);
    *dst.add(n) = 0;
}
fn guarded(f: impl FnOnce() -> Result<()>, err: *mut c_char, cap: usize) -> bool {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => true,
        other => {
            let message = match other {
                Ok(Err(s)) => s,
                Err(panic) => panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "Majiro runtime failure".into()),
                _ => unreachable!(),
            };
            unsafe { copy(&message, err, cap) };
            false
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn mj_probe(root: *const c_char) -> bool {
    catch_unwind(|| string(root).is_ok_and(|s| Installation::probe(Path::new(s)))).unwrap_or(false)
}
type FontVisitor = unsafe extern "C" fn(*mut c_void, *const u8, usize);
type FontArchive = unsafe extern "C" fn(*const c_char, *mut c_void, FontVisitor);

unsafe extern "C" fn visit_font(user: *mut c_void, bytes: *const u8, length: usize) {
    if !user.is_null() && !bytes.is_null() && (1..=48 * 1024 * 1024).contains(&length) {
        let visit = &mut *user.cast::<&mut dyn FnMut(&[u8])>();
        let _ = catch_unwind(AssertUnwindSafe(|| visit(slice::from_raw_parts(bytes, length))));
    }
}
#[no_mangle]
pub unsafe extern "C" fn mj_open(
    root: *const c_char,
    entry: *const c_char,
    bank: *const c_char,
    font: *const c_char,
    encoding: *const c_char,
    read_archive: Option<FontArchive>,
    err: *mut c_char,
    cap: usize,
) -> *mut EmbeddedGame {
    let mut result = ptr::null_mut();
    guarded(
        || {
            let entry = string(entry).ok().filter(|s| !s.is_empty()).map(Path::new);
            let font = string(font).ok().filter(|s| !s.is_empty()).map(Path::new);
            result = Box::into_raw(Box::new(EmbeddedGame::open(
                Path::new(string(root)?),
                entry,
                Path::new(string(bank)?),
                font,
                string(encoding).unwrap_or(""),
                |path, mut visit| {
                    if let (Some(read), Some(path)) = (read_archive, path.to_str().and_then(|s| CString::new(s).ok())) {
                        read(path.as_ptr(), (&mut visit as *mut &mut dyn FnMut(&[u8])).cast(), visit_font);
                    }
                },
            )?));
            Ok(())
        },
        err,
        cap,
    );
    result
}
#[no_mangle]
pub unsafe extern "C" fn mj_close(game: *mut EmbeddedGame, err: *mut c_char, cap: usize) -> bool {
    if game.is_null() {
        return true;
    }
    guarded(
        || {
            let mut game = Box::from_raw(game);
            if game.close() {
                Ok(())
            } else {
                Err("Majiro could not persist its system data".into())
            }
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_tick(game: &mut EmbeddedGame, err: *mut c_char, cap: usize) -> bool {
    guarded(|| game.tick(), err, cap)
}
#[no_mangle]
pub extern "C" fn mj_set_client_size(game: &mut EmbeddedGame, width: u32, height: u32) {
    game.session.set_client_size(width, height);
}
#[no_mangle]
pub unsafe extern "C" fn mj_frame(
    game: &EmbeddedGame,
    width: &mut u32,
    height: &mut u32,
    serial: &mut u64,
) {
    (*width, *height, *serial) = (game.width, game.height, game.serial);
}
#[no_mangle]
pub unsafe extern "C" fn mj_read(
    game: &EmbeddedGame,
    out: *mut u8,
    size: usize,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            if out.is_null() || size > isize::MAX as usize {
                return Err("invalid Majiro frame buffer".into());
            }
            game.read(slice::from_raw_parts_mut(out, size))
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_pause(
    game: &mut EmbeddedGame,
    paused: bool,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            game.pause(paused);
            Ok(())
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_take_request(
    game: &mut EmbeddedGame,
    operation: *mut c_char,
    operation_cap: usize,
    argument: *mut c_char,
    argument_cap: usize,
) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if let Some((name, value)) = game.take_request() {
            if operation_cap <= name.len() || argument_cap <= value.len() {
                let required = name.len().max(value.len()) + 1;
                game.requests.push_front((name, value));
                return required;
            }
            copy(name, operation, operation_cap);
            copy(&value, argument, argument_cap);
            1
        } else {
            0
        }
    }))
    .unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn mj_answer_export(
    game: &mut EmbeddedGame,
    path: *const c_char,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            game.answer_export(string(path)?);
            Ok(())
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_window_command(game: &mut EmbeddedGame, id: u32, err: *mut c_char, cap: usize) -> bool {
    guarded(|| game.window_command(id), err, cap)
}
#[no_mangle]
pub unsafe extern "C" fn mj_answer_form(
    game: &mut EmbeddedGame, response: *const c_char, err: *mut c_char, cap: usize,
) -> bool {
    guarded(|| { game.answer_form(string(response)?); Ok(()) }, err, cap)
}
#[no_mangle]
pub unsafe extern "C" fn mj_answer_message(
    game: &mut EmbeddedGame,
    accepted: bool,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            game.answer_message_box(accepted);
            Ok(())
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_answer_dialog(
    game: &mut EmbeddedGame,
    text: *const c_char,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            game.answer_dialog(string(text)?);
            Ok(())
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_input(
    game: &mut EmbeddedGame,
    kind: u32,
    x: i32,
    y: i32,
    value: i32,
    err: *mut c_char,
    cap: usize,
) -> bool {
    guarded(
        || {
            let event = match kind {
                1 | 3 => Input::PointerButton {
                    button: match value {
                        0 => PointerButton::Left,
                        1 => PointerButton::Right,
                        2 => PointerButton::Middle,
                        _ => return Ok(()),
                    },
                    pressed: kind == 1,
                    x,
                    y,
                },
                2 => Input::PointerMove { x, y },
                4 if value != 0 => Input::Wheel { up: value > 0 },
                5 | 6 if (1..=255).contains(&value) => Input::Key {
                    virtual_key: value as u8,
                    pressed: kind == 5,
                },
                8 => {
                    game.input(Input::Key {
                        virtual_key: 0x1b,
                        pressed: true,
                    });
                    Input::Key {
                        virtual_key: 0x1b,
                        pressed: false,
                    }
                }
                _ => return Ok(()),
            };
            game.input(event);
            Ok(())
        },
        err,
        cap,
    )
}
#[no_mangle]
pub unsafe extern "C" fn mj_debug(game: &EmbeddedGame, dst: *mut c_char, capacity: usize) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        let json = game.debug_state();
        copy(&json, dst, capacity);
        json.len()
    }))
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn mj_install_cells(open: engine::platform_services::OpenCellFace,
    render: engine::platform_services::RenderCell, close: engine::platform_services::CloseCellFace) {
    engine::platform_services::install_cells(engine::platform_services::CellServices {open,render,close});
}
