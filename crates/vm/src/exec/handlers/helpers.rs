use crate::value::Value;
use std::rc::Rc;
#[derive(Clone, Copy)]
pub(super) struct InnerArgs<'a> {
    values: &'a [Value],
    len: usize,
}
impl<'a> InnerArgs<'a> {
    pub(super) fn new(values: &'a [Value], declared_count: usize) -> Self {
        Self {
            values,
            len: declared_count.min(values.len()),
        }
    }
    pub(super) fn len(self) -> usize {
        self.len
    }
    pub(super) fn top(self, n: usize) -> Option<&'a Value> {
        (n < self.len).then(|| self.values.get(self.len - 1 - n)).flatten()
    }
    pub(super) fn int(self, n: usize) -> Option<i32> {
        self.top(n).and_then(Value::as_int)
    }
    pub(super) fn int_or(self, n: usize, default: i32) -> i32 {
        self.int(n).unwrap_or(default)
    }
    pub(super) fn bytes(self, n: usize) -> Option<&'a [u8]> {
        self.top(n).and_then(Value::as_str_bytes)
    }
    pub(super) fn bytes_or_empty(self, n: usize) -> &'a [u8] {
        self.bytes(n).unwrap_or(&[])
    }
    pub(super) fn cstr(self, n: usize) -> &'a [u8] {
        let bytes = self.bytes_or_empty(n);
        bytes.split(|&byte| byte == 0).next().unwrap_or(bytes)
    }
}
pub(crate) fn mbcs_compare(encoding: &'static encoding_rs::Encoding, a: &[u8], b: &[u8]) -> i32 {
    let a = a.split(|&b| b == 0).next().unwrap_or_default();
    let b = b.split(|&b| b == 0).next().unwrap_or_default();
    let folded = |bytes: &[u8], i: usize| {
        let width = crate::text::encoded_char_width(encoding, &bytes[i..]);
        if width == 1 {
            u32::from(bytes[i].to_ascii_lowercase())
        } else {
            bytes[i..i + width].iter().fold(0u32, |value, b| value << 8 | u32::from(*b))
        }
    };
    let a_chars = crate::text::encoded_char_indices(encoding, a).map(|i| folded(a, i));
    let b_chars = crate::text::encoded_char_indices(encoding, b).map(|i| folded(b, i));
    let ordering = a_chars.cmp(b_chars);
    if !ordering.is_eq() {
        let equal = match (utf8_override_text(a), utf8_override_text(b)) {
            (Some(text), None) => text.eq_ignore_ascii_case(&encoding.decode(b).0),
            (None, Some(text)) => text.eq_ignore_ascii_case(&encoding.decode(a).0),
            _ => false,
        };
        if equal { return 0; }
    }
    ordering as i32
}
pub(crate) fn utf8_override_text(bytes: &[u8]) -> Option<&str> {
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).ok()?;
    (!text.is_ascii()).then_some(text)
}
pub(crate) fn c_string_concat(left: &[u8], right: &[u8]) -> Vec<u8> {
    let left_end = left.iter().position(|&byte| byte == 0).unwrap_or(left.len());
    let right_end = right.iter().position(|&byte| byte == 0).unwrap_or(right.len());
    let terminated = left_end < left.len() || right_end < right.len();
    let mut result = Vec::with_capacity(left_end + right_end + usize::from(terminated));
    result.extend_from_slice(&left[..left_end]);
    result.extend_from_slice(&right[..right_end]);
    if terminated {
        result.push(0);
    }
    result
}
#[inline]
pub(crate) fn cur_f(v: &Value) -> f64 {
    match v.type_tag {
        crate::value::TAG_FLOAT => f32::from_bits(v.bits) as f64,
        _ => v.bits as i32 as f64,
    }
}
pub(crate) fn write_array_cell_inner(
    data: &mut Option<Rc<crate::value::ValueData>>,
    linear: usize,
    v: Value,
) {
    if let Some(rc) = data {
        match Rc::make_mut(rc) {
            crate::value::ValueData::IntArray { cells, .. } => {
                if linear >= cells.len() {
                    cells.resize(linear + 1, Value::null());
                }
                cells[linear] = v;
            }
            crate::value::ValueData::StringArray { cells, .. } => {
                if linear >= cells.len() {
                    cells.resize(linear + 1, Value::string(vec![0]));
                }
                cells[linear] = v;
            }
            crate::value::ValueData::Str(_) => {}
        }
    }
}
pub(crate) fn values_compare(encoding: &'static encoding_rs::Encoding, a: &Value, b: &Value) -> i32 {
    use crate::value::{TAG_FLOAT, TAG_INT, TAG_STRING};
    match a.type_tag {
        TAG_INT => (a.bits as i32).wrapping_sub(b.bits as i32),
        TAG_FLOAT => {
            let af = f32::from_bits(a.bits) as f64;
            let bf = f32::from_bits(b.bits) as f64;
            if af < bf { -1 } else if af > bf { 1 } else { 0 }
        }
        TAG_STRING => {
            let ab = a.as_str_bytes().unwrap_or(&[]);
            let bb = b.as_str_bytes().unwrap_or(&[]);
            mbcs_compare(encoding, ab, bb)
        }
        _ => 0,
    }
}
pub(crate) fn values_not_equal(encoding: &'static encoding_rs::Encoding, a: &Value, b: &Value) -> bool {
    use crate::value::{TAG_FLOAT, TAG_INT, TAG_STRING};
    match a.type_tag {
        TAG_INT => a.bits != b.bits,
        TAG_FLOAT => f32::from_bits(a.bits) != f32::from_bits(b.bits),
        TAG_STRING => {
            let ab = a.as_str_bytes().unwrap_or(&[]);
            let bb = b.as_str_bytes().unwrap_or(&[]);
            mbcs_compare(encoding, ab, bb) != 0
        }
        _ => true,
    }
}

