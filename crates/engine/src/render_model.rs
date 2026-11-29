use std::sync::Arc;
#[derive(Clone, Debug)]
pub struct PresentationImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}
impl PresentationImage {
    pub fn composited_over_seed(
        seed: &[u8],
        seed_width: u32,
        seed_height: u32,
        patch: &PresentationImage,
    ) -> PresentationImage {
        let scale = (patch.width / seed_width.max(1)).max(1) as usize;
        let mut out = patch.pixels.as_ref().clone();
        let pw = patch.width as usize;
        let seed_w = seed_width as usize;
        let seed_h = seed_height as usize;
        for py in 0..patch.height as usize {
            let seed_y = (py / scale).min(seed_h.saturating_sub(1));
            for px in 0..pw {
                let p = (py * pw + px) * 4;
                if out[p + 3] != 0 {
                    continue;
                }
                let seed_x = (px / scale).min(seed_w.saturating_sub(1));
                let s = (seed_y * seed_w + seed_x) * 4;
                out[p..p + 4].copy_from_slice(&seed[s..s + 4]);
            }
        }
        PresentationImage {
            width: patch.width,
            height: patch.height,
            pixels: Arc::new(out),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageFillMode {
    Replace,
    Clear,
    Blend,
    Multiply,
    Overlay,
    AlphaReplace,
    AlphaBlend,
    ColourOnly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageCopyMode {
    Replace,
    Alpha,
    Multiply,
    ReverseMultiply,
    AlphaPlane,
    AlphaMultiply,
    AlphaReverseMultiply,
    Additive,
    SpriteMultiply,
    Lighten,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageColorMode {
    Invert,
    Sepia,
}
#[derive(Clone, Copy, Debug)]
pub struct PagePoint {
    pub x: i32,
    pub y: i32,
    pub color: u32,
    pub alpha_view: bool,
}
#[derive(Clone, Debug)]
pub enum PageOp {
    Points { destination: u32, points: Vec<PagePoint> },
    Fill {
        destination: u32,
        rect: [i32; 4],
        color: u32,
        mode: PageFillMode,
        parameter: i32,
    },
    Copy {
        source: u32,
        source_is_presented_scene: bool,
        destination: u32,
        source_rect: [i32; 4],
        destination_rect: [i32; 4],
        mode: PageCopyMode,
        parameter: i32,
        source_has_alpha: bool,
        destination_has_alpha: bool,
        source_alpha_view: bool,
        destination_alpha_view: bool,
    },
    TransformCopy {
        source: u32,
        source_is_presented_scene: bool,
        destination: u32,
        source_rect: [i32; 4],
        destination_rect: [i32; 4],
        clip_rect: [i32; 4],
        angle_degrees: f32,
        scale_x: f32,
        scale_y: f32,
        linear_filter: bool,
        mode: PageCopyMode,
        parameter: i32,
        source_has_alpha: bool,
        destination_has_alpha: bool,
    },
    Swap {
        source: u32,
        destination: u32,
        source_rect: [i32; 4],
        destination_x: i32,
        destination_y: i32,
        swap_alpha: bool,
    },
    Color {
        destination: u32,
        rect: [i32; 4],
        mode: PageColorMode,
        color_a: u32,
        color_b: u32,
        parameter: i32,
    },
    PresentationOverlay {
        destination: u32,
        physical_x: i32,
        physical_y: i32,
        width: u32,
        height: u32,
        pixels: Arc<Vec<u8>>,
        destination_has_alpha: bool,
    },
    UploadLogical { destination: u32, width: u32, height: u32, pixels: Arc<Vec<u8>> },
    UploadLogicalRect {
        destination: u32,
        page_width: u32,
        page_height: u32,
        rect: [i32; 4],
        pixels: Arc<Vec<u8>>,
    },
}
#[derive(Clone, Debug)]
pub struct RenderPage {
    pub handle: u32,
    pub debug_name: Option<Arc<str>>,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
    pub presentation_seed: Arc<Vec<u8>>,
    pub presentation: Option<Arc<PresentationImage>>,
}
#[derive(Clone, Debug)]
pub enum RenderMoviePixels {
    Bgra8(Arc<Vec<u8>>),
    Nv12 { luma: Arc<Vec<u8>>, chroma: Arc<Vec<u8>> },
}
#[derive(Clone, Debug)]
pub struct RenderMovieFrame {
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: RenderMoviePixels,
    pub x: f32,
    pub y: f32,
    pub output_width: f32,
    pub output_height: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderQuad {
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub source_x: f32,
    pub source_y: f32,
    pub source_width: f32,
    pub source_height: f32,
    pub alpha: f32,
    pub rotation_degrees: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub source_has_alpha: bool,
    pub draw_mode: u32,
}
#[derive(Clone, Debug)]
pub struct FrameMark {
    pub name: String,
    pub detail: String,
}
/// Majiro draws the complete composition into a destination rectangle. The
/// offsets determine the surrounding client dimensions, including when a
/// negative offset crops a zoomed image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayViewport {
    pub size: [i32; 2],
    pub margin: [i32; 2],
}

impl DisplayViewport {
    pub(crate) fn map_pointer(self, canvas: [u32; 2], point: [i32; 2], to_client: bool) -> [i32; 2] {
        let Some((origin, size)) = self.destination(canvas) else { return point; };
        std::array::from_fn(|axis| {
            let scale = f64::from(size[axis]) / f64::from(canvas[axis]);
            let origin = f64::from(origin[axis]);
            let p = f64::from(point[axis]);
            if to_client { (origin + p * scale).round() as i32 }
            else { ((p - origin) / scale).floor() as i32 }
        })
    }
    pub(crate) fn destination(self, canvas: [u32; 2]) -> Option<([f32; 2], [f32; 2])> {
        let mut origin = [0.0; 2];
        let mut size = [0.0; 2];
        for axis in 0..2 {
            let extent = i64::from(self.size[axis]) + 2 * i64::from(self.margin[axis]);
            if extent <= 0 || self.size[axis] <= 0 || canvas[axis] == 0 { return None; }
            let scale = canvas[axis] as f32 / extent as f32;
            origin[axis] = self.margin[axis] as f32 * scale;
            size[axis] = self.size[axis] as f32 * scale;
        }
        Some((origin, size))
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderFrame {
    pub pages: Vec<RenderPage>,
    pub rehydrate_pages: Vec<RenderPage>,
    pub page_ops: Vec<PageOp>,
    pub released_pages: Vec<u32>,
    pub retained_pages: Vec<u32>,
    pub display_page: Option<u32>,
    pub display_epoch: u64,
    pub quads: Vec<RenderQuad>,
    pub movie: Option<RenderMovieFrame>,
    pub display_viewport: Option<DisplayViewport>,
    pub viewport_offset: (i32, i32),
    pub marks: Vec<FrameMark>,
}
#[cfg(test)]
mod viewport_tests {
    use super::DisplayViewport;
    #[test]
    fn displayed_edges_and_pointer_warps_agree_for_inset_and_zoom() {
        let canvas = [800,600];
        let inset = DisplayViewport {size:[640,480],margin:[80,60]};
        assert_eq!(inset.destination(canvas),Some(([80.,60.],[640.,480.])));
        assert_eq!(inset.map_pointer(canvas,[79,59],false),[-2,-2]);
        assert_eq!(inset.map_pointer(canvas,[80,60],false),[0,0]);
        assert_eq!(inset.map_pointer(canvas,[800,600],true),[720,540]);
        let zoom = DisplayViewport {size:[800,600],margin:[-200,-150]};
        assert_eq!(zoom.map_pointer(canvas,[0,0],false),[200,150]);
        assert_eq!(zoom.map_pointer(canvas,[400,300],true),[400,300]);
        assert_eq!(zoom.destination([0,0]),None);
    }
}
/// A positive stretch with no effective rotation uses Majiro's separable
/// fixed-point resampler. Mirroring and rotation take the affine path.
pub(crate) fn native_smooth_scale(angle: f32, x: f32, y: f32) -> bool {
    angle.is_finite() && x.is_finite() && y.is_finite()
        && (f64::from(angle) * 1000.0).trunc() as i32 % 360_000 == 0
        && f64::from(x) > 0.002 && f64::from(y) > 0.002 && (x != 1.0 || y != 1.0)
}
