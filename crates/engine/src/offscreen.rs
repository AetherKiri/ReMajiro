use crate::render_model::{RenderFrame, RenderQuad};
use crate::GpuContext;

#[derive(Default)]
pub struct PresentedScene {
    initialized: bool,
    display: Option<u32>,
    epoch: u64,
    viewport: Option<crate::render_model::DisplayViewport>,
    offset: (i32, i32),
    movie_revision: Option<u64>,
    quads: Vec<RenderQuad>,
    retained: Vec<u32>,
}

pub(crate) struct Offscreen {
    pub texture: wgpu::Texture,
    readback: wgpu::Buffer,
    pitch: u32,
    presented: PresentedScene,
}

impl Offscreen {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Majiro embedded framebuffer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Majiro embedded frame readback"),
            size: u64::from(pitch) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            texture,
            readback,
            pitch,
            presented: PresentedScene::default(),
        }
    }

    pub fn needs_present(&mut self, frame: &RenderFrame) -> bool {
        self.presented.update(frame)
    }
}

impl PresentedScene {
    pub fn update(&mut self, frame: &RenderFrame) -> bool {
        let movie_revision = frame.movie.as_ref().map(|f| f.revision);
        if self.initialized
            && frame.pages.is_empty()
            && frame.page_ops.is_empty()
            && frame.released_pages.is_empty()
            && frame.marks.is_empty()
            && self.display == frame.display_page
            && self.epoch == frame.display_epoch
            && self.viewport == frame.display_viewport
            && self.offset == frame.viewport_offset
            && self.movie_revision == movie_revision
            && self.quads == frame.quads
            && self.retained == frame.retained_pages
        {
            return false;
        }
        self.initialized = true;
        self.display = frame.display_page;
        self.epoch = frame.display_epoch;
        self.viewport = frame.display_viewport;
        self.offset = frame.viewport_offset;
        self.movie_revision = movie_revision;
        self.quads.clone_from(&frame.quads);
        self.retained.clone_from(&frame.retained_pages);
        true
    }
}

impl Offscreen {
    pub fn read(&self, gpu: &GpuContext, output: &mut [u8]) -> Result<(), String> {
        let size = self.texture.size();
        let row = size.width as usize * 4;
        let used = row * size.height as usize;
        let pixels = output
            .get_mut(..used)
            .ok_or("Majiro frame buffer is too small")?;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        let (done, completed) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = done.send(result);
        });
        gpu.device
            .poll(wgpu::PollType::WaitForSubmissionIndex(submission))
            .map_err(|e| e.to_string())?;
        completed
            .recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        {
            let mapped = slice.get_mapped_range();
            if row == self.pitch as usize {
                pixels.copy_from_slice(&mapped[..used]);
            } else {
                for (dest, src) in pixels
                    .chunks_exact_mut(row)
                    .zip(mapped.chunks_exact(self.pitch as usize))
                {
                    dest.copy_from_slice(&src[..row]);
                }
            }
        }
        self.readback.unmap();
        Ok(())
    }
}
