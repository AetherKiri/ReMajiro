use crate::GpuContext;

pub(crate) struct Offscreen {
    pub texture: wgpu::Texture,
    readback: wgpu::Buffer,
    pitch: u32,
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
        }
    }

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
