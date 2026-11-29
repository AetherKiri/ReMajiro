use super::{base_page_handle, clipped_copy_rects, EngineHost};
use std::sync::Arc;
use vm::host::TableCopyMode;

impl EngineHost {
    pub(super) fn table_copy_impl(
        &mut self,
        mode: TableCopyMode,
        source: u32,
        rect: [i32; 4],
        destination: u32,
        position: [i32; 2],
        mask: u32,
        table: &[u32; 256],
    ) {
        let destination = base_page_handle(destination);
        let has_alpha = self.page_has_alpha_semantics(destination);
        let Some(src) = self.page_for_read(source) else {
            return;
        };
        let Some(mask) = self.page_for_read(mask) else {
            return;
        };
        let Some(dst) = self.pages.get_mut(&destination) else {
            return;
        };
        let Some(indices) = mask.indexed_samples.as_deref() else {
            return;
        };
        let Some((sx, sy, dx, dy, w, h)) = clipped_copy_rects(
            &src,
            dst,
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            position[0],
            position[1],
        ) else {
            return;
        };
        let w = w.min((mask.width as usize).saturating_sub(sx));
        let h = h.min((mask.height as usize).saturating_sub(sy));
        if w == 0 || h == 0 {
            return;
        }
        if mode == TableCopyMode::Outline
            && (dst.indexed_samples.is_some() || src.indexed_samples.is_some())
        {
            return;
        }
        let src_width = src.width as usize;
        let dst_width = dst.width as usize;
        let mask_width = mask.width as usize;
        if let Some(samples) = &mut dst.indexed_samples {
            let Some(colors) = src.indexed_samples.as_deref() else {
                return;
            };
            let samples = Arc::make_mut(samples);
            for row in 0..h {
                for col in 0..w {
                    let mask_idx = (sy + row) * mask_width + sx + col;
                    let source = colors[(sy + row) * src_width + sx + col];
                    let dest = &mut samples[(dy + row) * dst_width + dx + col];
                    *dest = blend(source, *dest, table[usize::from(indices[mask_idx])] as i32);
                }
            }
        } else {
            let pixels = Arc::make_mut(&mut dst.pixels);
            for row in 0..h {
                for col in 0..w {
                    let from = ((sy + row) * src_width + sx + col) * 4;
                    let to = ((dy + row) * dst_width + dx + col) * 4;
                    let entry = table[usize::from(indices[(sy + row) * mask_width + sx + col])];
                    let source = &src.pixels[from..from + 4];
                    let target = &mut pixels[to..to + 4];
                    match mode {
                        TableCopyMode::Alpha => {
                            for channel in 0..3 {
                                target[channel] =
                                    blend(source[channel], target[channel], entry as i32);
                            }
                            if has_alpha {
                                let anti = (entry as i32).clamp(0, 255) as u16;
                                target[3] =
                                    255 - ((u16::from(255 - target[3]) * (anti + 1)) >> 8) as u8;
                            }
                        }
                        TableCopyMode::Outline => {
                            outline(source, target, entry, has_alpha && src.alpha_masked)
                        }
                    }
                }
            }
        }
        let rect = [dx as i32, dy as i32, w as i32, h as i32];
        self.mark_page_dirty_rect(destination, rect[0], rect[1], rect[2], rect[3]);
        if has_alpha {
            self.sync_bound_alpha_from_color_rect(destination, rect[0], rect[1], rect[2], rect[3]);
        }
        self.refresh_alpha_links_rect(destination, rect[0], rect[1], rect[2], rect[3]);
        self.queue_logical_rect(destination, rect);
        self.queue_alpha_copy_mirrors(
            destination,
            destination,
            rect,
            rect,
            crate::PageCopyMode::AlphaPlane,
        );
    }
}

fn blend(source: u8, destination: u8, transparency: i32) -> u8 {
    let weight = transparency.clamp(0, 255) as u16 + 1;
    match weight {
        1 | 2 => source,
        255 | 256 => destination,
        _ => ((u16::from(source) * (257 - weight) + u16::from(destination) * weight) >> 8) as u8,
    }
}

fn outline(source: &[u8], dest: &mut [u8], entry: u32, with_alpha: bool) {
    let [r, g, b, control] = entry.to_le_bytes();
    let rgb = [r, g, b];
    let amount = u16::from(control & 15);
    match (control >> 6, (control >> 4) & 3) {
        (0, op @ 0..=2) => {
            for i in 0..3 {
                dest[i] = match op {
                    0 => {
                        ((u16::from(source[i]) * (15 - amount) + u16::from(dest[i]) * amount) / 15)
                            as u8
                    }
                    1 => source[i].saturating_add(rgb[i]),
                    _ => source[i].saturating_sub(rgb[i]),
                };
            }
            if with_alpha {
                dest[3] = source[3];
            }
        }
        (1, op @ 1..=2) => {
            for i in 0..3 {
                dest[i] = if op == 1 {
                    dest[i].saturating_add(rgb[i])
                } else {
                    dest[i].saturating_sub(rgb[i])
                };
            }
        }
        (2, _) => {
            dest[..3].copy_from_slice(&rgb);
            if with_alpha {
                let src_anti = u16::from(255 - source[3]);
                let dst_anti = u16::from(255 - dest[3]);
                let anti = if control == 0x80 {
                    (src_anti * dst_anti) >> 8
                } else {
                    src_anti.min(dst_anti).min(amount * 17)
                };
                dest[3] = 255 - anti as u8;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexed_transitions_use_native_transparency_and_channel_order() {
        assert_eq!(
            [blend(224, 16, 0), blend(224, 16, 127), blend(224, 16, 255)],
            [224, 120, 16]
        );
        let source = [90, 55, 10, 155];
        let mut pixel = [78, 80, 40, 175];
        outline(&source, &mut pixel, 0x80030201, true);
        assert_eq!(pixel, [1, 2, 3, 224]);
        outline(&source, &mut pixel, 0x10020107, true);
        assert_eq!(pixel, [97, 56, 12, 155]);
        outline(&source, &mut pixel, 0xc0000000, true);
        assert_eq!(pixel, [97, 56, 12, 155]);
    }
}
