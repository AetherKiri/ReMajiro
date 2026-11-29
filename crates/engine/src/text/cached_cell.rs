use super::{raster_glyph, Font, PendingGlyph, RasterGlyph};
use formats::font_cache::FontCache;

#[derive(Clone, Copy)]
pub(super) struct CachedCell {
    pub advance: i32,
    scale_x: f32,
    scale_y: f32,
    origin_x: f32,
    baseline: f32,
}

impl CachedCell {
    // GDI takes a positive cell height and an average character width. The stored
    // masks retain the actual metrics of the face used to create this FCD.
    pub fn measure(
        cache: &FontCache,
        font: &Font,
        encoding: &'static encoding_rs::Encoding,
    ) -> Option<Self> {
        let size = (cache.height / 4) as f32;
        let mut samples = Vec::new();
        for ch in ['日', '中', '田', '口', '月', '目', '木', '人', '国', '山'] {
            let mut utf8 = [0; 4];
            let (bytes, _, invalid) = encoding.encode(ch.encode_utf8(&mut utf8));
            let Ok(code) = <[u8; 2]>::try_from(bytes.as_ref()) else {
                continue;
            };
            if invalid || font.lookup_glyph_index(ch) == 0 {
                continue;
            }
            let Some((width, mask)) = cache.glyph(u16::from_le_bytes(code)) else {
                continue;
            };
            let metrics = font.metrics(ch, size);
            let bounds = metrics.bounds;
            if metrics.advance_width <= 0.0 || bounds.height <= 0.0 {
                continue;
            }
            let mut left = width;
            let mut top = mask.len();
            let mut bottom = 0;
            for (i, _) in mask.iter().enumerate().filter(|(_, pixel)| **pixel < 128) {
                left = left.min(i % width);
                top = top.min(i / width);
                bottom = bottom.max(i / width);
            }
            if bottom <= top {
                continue;
            }
            let scale_x = width as f32 / metrics.advance_width;
            let scale_y = (bottom - top + 1) as f32 / bounds.height;
            if !(0.25..=4.0).contains(&scale_x) || !(0.25..=4.0).contains(&scale_y) {
                continue;
            }
            samples.push(Self {
                advance: width as i32,
                scale_x,
                scale_y,
                origin_x: left as f32 - bounds.xmin * scale_x,
                baseline: top as f32 + (bounds.ymin + bounds.height) * scale_y,
            });
        }
        let advance = samples.first()?.advance;
        if samples.len() < 3 || !samples.iter().all(|cell| cell.advance == advance) {
            return None;
        }
        let median = |component: fn(&Self) -> f32| {
            let mut values: Vec<_> = samples.iter().map(component).collect();
            values.sort_by(f32::total_cmp);
            values[values.len() / 2]
        };
        Some(Self {
            advance,
            scale_x: median(|cell| cell.scale_x),
            scale_y: median(|cell| cell.scale_y),
            origin_x: median(|cell| cell.origin_x),
            baseline: median(|cell| cell.baseline),
        })
    }

    pub fn for_ideograph(self, ch: char) -> Option<Self> {
        matches!(ch, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}').then_some(self)
    }

    pub fn raster(self, font: &Font, glyph: PendingGlyph, anti: bool, scale: f32) -> RasterGlyph {
        let mut local = glyph;
        local.size *= self.scale_y * scale;
        local.horizontal_scale = self.scale_x / self.scale_y;
        let mut raster = raster_glyph(font, local, anti);
        raster.xmin += (self.origin_x * scale).round() as i32;
        raster.ymin += ((glyph.size - self.baseline) * scale).round() as i32;
        raster
    }
}
