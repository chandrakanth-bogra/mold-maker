//! Render scenes to PNG without a window (CI, screenshots, thumbnails).

use anyhow::{anyhow, Result};
use image::RgbaImage;

use crate::{GpuScene, Look, OrbitCamera, Scene, SceneRenderer, Targets};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub struct Headless {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    renderer: SceneRenderer,
}

impl Headless {
    pub fn new() -> Result<Headless> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| anyhow!("no GPU adapter: {e}"))?;
        let adapter_name = format!("{} ({:?})", adapter.get_info().name, adapter.get_info().backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mold-headless"),
            required_limits: adapter.limits(),
            ..Default::default()
        }))?;
        let renderer = SceneRenderer::new(&device, FORMAT);
        Ok(Headless { device, queue, adapter_name, renderer })
    }

    /// Render one view. `bg` is the clear colour (linear).
    pub fn render(&self, scene: &Scene, cam: &OrbitCamera, size: [u32; 2], bg: [f64; 3]) -> Result<RgbaImage> {
        let gpu = GpuScene::upload(&self.device, &self.queue, scene);
        let t = Targets::new(&self.device, size, FORMAT, wgpu::TextureUsages::COPY_SRC);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.renderer.draw(
            &self.queue,
            &mut enc,
            &t.msaa,
            &t.resolve,
            &t.depth,
            Some(&gpu),
            cam,
            size[0] as f32 / size[1] as f32,
            bg,
            Look::default(),
        );
        let row = (size[0] * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mold-readback"),
            size: (row * size[1]) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.resolve_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(size[1]) },
            },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| anyhow!("{e}"))?;
        let data = slice.get_mapped_range().map_err(|e| anyhow!("{e:?}"))?;
        let mut img = RgbaImage::new(size[0], size[1]);
        for y in 0..size[1] {
            let src = &data[(y * row) as usize..(y * row + size[0] * 4) as usize];
            img.as_mut()[(y * size[0] * 4) as usize..((y + 1) * size[0] * 4) as usize].copy_from_slice(src);
        }
        Ok(img)
    }

    /// Fit the camera to the scene, then render.
    pub fn render_framed(&self, scene: &Scene, mut cam: OrbitCamera, size: [u32; 2], bg: [f64; 3]) -> Result<RgbaImage> {
        cam.frame(scene, size[0] as f32 / size[1] as f32);
        self.render(scene, &cam, size, bg)
    }
}
