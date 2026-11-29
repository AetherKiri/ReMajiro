use super::PendingGlyph;

const HEAD: &str = "ー、。，．」』）？！ぁぃぅぇぉっゃゅょゎァィゥェォャュョヮヵヶ゛゜ゝゞヽヾ〟・…：；‐】〕］｝〉》";
const END: &str = "「『（【‘“〔［｛〈《";

pub(super) struct LineBreaks {
    mode: i32,
    pub indent: bool,
    pub offset: i32,
    head: String,
    end: String,
}

impl Default for LineBreaks {
    fn default() -> Self {
        Self::new(encoding_rs::SHIFT_JIS, 0, true, 0, None, None)
    }
}

impl LineBreaks {
    pub fn new(
        encoding: &'static encoding_rs::Encoding,
        mode: i32,
        indent: bool,
        offset: i32,
        head: Option<&[u8]>,
        end: Option<&[u8]>,
    ) -> Self {
        let chars = |bytes: Option<&[u8]>, default: &str| match bytes {
            Some(b) => encoding.decode(super::c_bytes(b)).0.into_owned(),
            None => default.to_owned(),
        };
        Self {
            mode,
            indent,
            offset,
            head: chars(head, HEAD),
            end: chars(end, END),
        }
    }

    pub fn break_before(
        &self,
        remaining: i32,
        advance: i32,
        half_width: i32,
        next: char,
        line: &[PendingGlyph],
    ) -> Option<usize> {
        let full = half_width.saturating_mul(2);
        let ends_open = line.last().is_some_and(|g| self.end.contains(g.ch));
        if self.mode >= 2
            && advance > remaining.saturating_sub(full.saturating_mul(self.mode))
            && !ends_open
            && !self.head.contains(next)
            && !line.is_empty()
        {
            return Some(0);
        }
        if advance <= remaining {
            return None;
        }
        if line.len() < 2 {
            return Some(0);
        }
        let last = line[line.len() - 1].ch;
        let return_last = if self.mode == 0 {
            ends_open || self.head.contains(next)
        } else {
            full > remaining && !self.head.contains(last)
        };
        let count = if !return_last {
            0
        } else if self.end.contains(line[line.len() - 2].ch) {
            if self.mode == 0 {
                0
            } else {
                2
            }
        } else {
            1
        };
        Some(count)
    }
}

#[cfg(test)]
mod tests {
    use crate::text::TextRenderer;

    fn positions(mode: i32, width: i32, text: &str, head: &[u8], end: &[u8]) -> Vec<(i32, i32)> {
        let mut t = TextRenderer::from_fonts(Vec::new(), None);
        t.configure(0, 0, 0, width, 400);
        t.configure_line_breaks(mode, false, 0, Some(head), Some(end));
        t.push_text(text, false);
        t.dialogue.pending.iter().map(|g| (g.x, g.y)).collect()
    }

    #[test]
    fn reserve_last_cell_and_keep_authored_punctuation_together() {
        assert_eq!(
            positions(0, 60, "ABCD", b"!", b"("),
            [(0, 0), (20, 0), (40, 0), (0, 25)]
        );
        assert_eq!(
            positions(1, 60, "ABCD", b"!", b"("),
            [(0, 0), (20, 0), (0, 25), (20, 25)]
        );
        assert_eq!(
            positions(1, 60, "A(BC", b"!", b"("),
            [(0, 0), (0, 25), (20, 25), (40, 25)]
        );
        assert_eq!(
            positions(1, 60, "AB!C", b"!", b"("),
            [(0, 0), (20, 0), (40, 0), (0, 25)]
        );
        assert_eq!(
            positions(2, 100, "ABCD", b"!", b"("),
            [(0, 0), (20, 0), (40, 0), (0, 25)]
        );
        assert_eq!(
            positions(2, 100, "ABC!", b"!", b"("),
            [(0, 0), (20, 0), (40, 0), (60, 0)]
        );
    }

    #[test]
    fn opening_quote_uses_the_configured_continuation_indent() {
        let mut t = TextRenderer::from_fonts(Vec::new(), None);
        t.configure(0, 0, 0, 140, 100);
        t.configure_line_breaks(0, true, -2, None, None);
        t.push_text("「甲\n　乙", false);
        let positions: Vec<_> = t
            .dialogue
            .pending
            .iter()
            .map(|g| (g.ch, g.x, g.y))
            .collect();
        assert_eq!(positions, [('「', 0, 0), ('甲', 20, 0), ('乙', 18, 25)]);
    }
}
