use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, CFTypeRef, TCFType},
    string::{CFString, CFStringRef},
    url::{CFURLRef, CFURL},
};
use std::{ffi::c_void, path::PathBuf, ptr};

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    fn CTFontManagerCopyAvailableFontFamilyNames() -> CFArrayRef;
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: *const c_void) -> CFTypeRef;
    fn CTFontGetGlyphsForCharacters(
        font: CFTypeRef,
        chars: *const u16,
        glyphs: *mut u16,
        count: isize,
    ) -> bool;
    fn CTFontGetSymbolicTraits(font: CFTypeRef) -> u32;
    fn CTFontCopyAttribute(font: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    static kCTFontURLAttribute: CFStringRef;
}
fn font(name: &CFString) -> Option<CFType> {
    let font = unsafe { CTFontCreateWithName(name.as_concrete_TypeRef(), 24.0, ptr::null()) };
    (!font.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(font) })
}
pub(super) fn families(proportional: bool, sample: u16) -> Vec<String> {
    let raw = unsafe { CTFontManagerCopyAvailableFontFamilyNames() };
    if raw.is_null() {
        return Vec::new();
    }
    let families: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(raw) };
    families
        .iter()
        .filter_map(|name| {
            let font = font(&name)?;
            let mut glyph = 0;
            let matches = unsafe {
                let mono = CTFontGetSymbolicTraits(font.as_CFTypeRef()) & (1 << 10) != 0;
                (proportional || mono)
                    && CTFontGetGlyphsForCharacters(font.as_CFTypeRef(), &sample, &mut glyph, 1)
            };
            matches.then(|| name.to_string())
        })
        .collect()
}
pub(super) fn path(name: &str) -> Option<PathBuf> {
    let font = font(&CFString::new(name))?;
    let value = unsafe { CTFontCopyAttribute(font.as_CFTypeRef(), kCTFontURLAttribute) };
    if value.is_null() {
        return None;
    }
    unsafe { CFURL::wrap_under_create_rule(value as CFURLRef) }.to_path()
}
