//! The 3D view inside egui: mold-render draws into an offscreen texture
//! (4x MSAA) that egui paints as an image. Explode and section changes only
//! touch a uniform, so dragging their sliders costs nothing.

use eframe::egui;
use egui_wgpu::wgpu;
use mold_render::{GpuScene, Look, OrbitCamera, Scene, SceneRenderer, Targets};

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const BG: [f64; 3] = [0.016, 0.018, 0.024];

pub struct Viewer {
    renderer: SceneRenderer,
    targets: Option<(Targets, egui::TextureId)>,
    gpu: Option<GpuScene>,
    bounds: Option<(glam::Vec3, glam::Vec3)>,
    pub camera: OrbitCamera,
    pub look: Look,
    /// set when the next frame should fit the scene
    pub reframe: bool,
}

impl Viewer {
    pub fn new(rs: &egui_wgpu::RenderState) -> Viewer {
        Viewer {
            renderer: SceneRenderer::new(&rs.device, COLOR_FORMAT),
            targets: None,
            gpu: None,
            bounds: None,
            camera: OrbitCamera::default(),
            look: Look::default(),
            reframe: true,
        }
    }

    pub fn set_scene(&mut self, rs: &egui_wgpu::RenderState, scene: Scene, reframe: bool) {
        self.gpu = Some(GpuScene::upload(&rs.device, &rs.queue, &scene));
        self.bounds = (!scene.is_empty()).then_some((scene.min, scene.max));
        self.reframe |= reframe;
    }

    pub fn clear(&mut self) {
        self.gpu = None;
        self.bounds = None;
    }

    pub fn frame_now(&mut self, aspect: f32) {
        if let Some((min, max)) = self.bounds {
            self.camera.frame_bounds(min, max, aspect);
        }
    }

    pub fn render(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) -> egui::TextureId {
        let size = [size[0].clamp(1, 8192), size[1].clamp(1, 8192)];
        let aspect = size[0] as f32 / size[1] as f32;
        if self.reframe && self.bounds.is_some() {
            self.frame_now(aspect);
            self.reframe = false;
        }
        if self.targets.as_ref().map(|t| t.0.size) != Some(size) {
            let t = Targets::new(&rs.device, size, COLOR_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING);
            let mut r = rs.renderer.write();
            let id = match self.targets.take() {
                Some((_, id)) => {
                    r.update_egui_texture_from_wgpu_texture(&rs.device, &t.resolve, wgpu::FilterMode::Linear, id);
                    id
                }
                None => r.register_native_texture(&rs.device, &t.resolve, wgpu::FilterMode::Linear),
            };
            self.targets = Some((t, id));
        }
        let (t, id) = self.targets.as_ref().unwrap();
        let mut enc = rs.device.create_command_encoder(&Default::default());
        self.renderer.draw(&rs.queue, &mut enc, &t.msaa, &t.resolve, &t.depth, self.gpu.as_ref(), &self.camera, aspect, BG, self.look);
        rs.queue.submit([enc.finish()]);
        *id
    }
}
