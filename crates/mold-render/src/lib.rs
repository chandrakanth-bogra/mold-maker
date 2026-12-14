//! Mesh renderer used by the desktop/web app and by the headless screenshot
//! tool. Draws coloured meshes with two-sided lighting (cut faces and cavity
//! walls stay readable), 4x MSAA and a depth buffer.

#[cfg(feature = "headless")]
pub mod headless;
pub mod views;

use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{Mat4, Vec3};
use mold_core::Mesh;

pub use wgpu;

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SAMPLES: u32 = 4;

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
    // x: explode amount (0..1); y: 1 = clip on
    params: vec4<f32>,
    // section plane: keep points where dot(n, p) <= w
    clip: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) offset: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) world: vec3<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    let p = v.pos + v.offset * u.params.x;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.normal = v.normal;
    o.color = v.color;
    // the section plane cuts in the parts' own (unexploded) frame
    o.world = v.pos;
    return o;
}

@fragment
fn fs_main(i: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if (u.params.y > 0.5 && dot(u.clip.xyz, i.world) > u.clip.w) {
        discard;
    }
    var n = normalize(i.normal);
    let v = normalize(u.eye.xyz - i.world);
    var tint = 1.0;
    if (dot(n, v) < 0.0) {
        // looking at the inside of a surface: flip and darken a little
        n = -n;
        tint = 0.75;
    }
    let l = normalize(u.light_dir.xyz);
    let key = max(dot(n, l), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.5, -0.4, 0.5))), 0.0) * 0.3;
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * 0.25;
    let h = normalize(l + v);
    let spec = pow(max(dot(n, h), 0.0), 40.0) * 0.18;
    let light = 0.24 + 0.62 * key + fill + rim;
    return vec4<f32>(i.color * light * tint + vec3<f32>(spec), 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// added to `pos` times the explode amount
    pub offset: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light_dir: [f32; 4],
    params: [f32; 4],
    clip: [f32; 4],
}

/// Per-frame look: explode amount and an optional section plane.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    /// 0 = assembled, 1 = fully apart (moves each part by its offset)
    pub explode: f32,
    /// (normal, offset): hide everything where dot(normal, p) > offset
    pub clip: Option<(Vec3, f32)>,
}

/// A list of flat-shaded, per-vertex coloured triangles.
#[derive(Default, Clone)]
pub struct Scene {
    pub verts: Vec<Vertex>,
    pub min: Vec3,
    pub max: Vec3,
}

impl Scene {
    pub fn new() -> Scene {
        Scene { verts: Vec::new(), min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN) }
    }

    /// Add a mesh transformed by `xf`, one colour for the whole mesh.
    pub fn add(&mut self, mesh: &Mesh, xf: Mat4, color: [f32; 3]) {
        self.add_with(mesh, xf, |_| color);
    }

    /// Add a mesh with a colour per triangle.
    pub fn add_with(&mut self, mesh: &Mesh, xf: Mat4, color: impl Fn(usize) -> [f32; 3]) {
        self.add_part(mesh, xf, Vec3::ZERO, color);
    }

    /// Add a mesh that moves by `offset` when the view is exploded.
    pub fn add_part(&mut self, mesh: &Mesh, xf: Mat4, offset: Vec3, color: impl Fn(usize) -> [f32; 3]) {
        let off = offset.to_array();
        self.verts.reserve(mesh.triangles.len() * 3);
        for (ti, t) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = t.map(|i| xf.transform_point3(mesh.positions[i as usize]));
            let n = (b - a).cross(c - a).normalize_or_zero().to_array();
            let col = color(ti);
            for p in [a, b, c] {
                self.min = self.min.min(p);
                self.max = self.max.max(p);
                self.verts.push(Vertex { pos: p.to_array(), normal: n, color: col, offset: off });
                self.min = self.min.min(p + offset);
                self.max = self.max.max(p + offset);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.verts.is_empty()
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn radius(&self) -> f32 {
        ((self.max - self.min).length() * 0.5).max(0.5)
    }
}

/// Orbit camera around `target`, Z up.
#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_deg: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self { target: Vec3::ZERO, distance: 100.0, yaw: -0.9, pitch: 0.55, fov_deg: 35.0 }
    }
}

impl OrbitCamera {
    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * cy, cp * sy, sp) * self.distance
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let up = if self.pitch.abs() > 1.5 { Vec3::Y } else { Vec3::Z };
        let view = look_at_mat4(self.eye(), self.target, up);
        let near = (self.distance * 0.01).max(0.01);
        let far = self.distance * 20.0;
        directx::perspective(self.fov_deg.to_radians(), aspect, near, far) * view
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-1.55, 1.55);
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.002).exp()).max(0.1);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let fwd = (self.target - self.eye()).normalize_or_zero();
        let right = fwd.cross(Vec3::Z).normalize_or_zero();
        let up = right.cross(fwd);
        let k = self.distance * 0.0015;
        self.target += (-right * dx + up * dy) * k;
    }

    /// Fit the whole scene in view, keeping yaw and pitch.
    pub fn frame(&mut self, scene: &Scene, aspect: f32) {
        if scene.is_empty() {
            return;
        }
        self.frame_bounds(scene.min, scene.max, aspect);
    }

    /// Fit a box in view, keeping yaw and pitch.
    pub fn frame_bounds(&mut self, min: Vec3, max: Vec3, aspect: f32) {
        if min.x > max.x {
            return;
        }
        self.target = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(0.5);
        let half = (self.fov_deg.to_radians() * 0.5).tan() * aspect.min(1.0);
        self.distance = radius / half.max(0.05) * 1.05;
    }
}

/// Pipeline and uniforms; draws a `GpuScene` into any colour target.
pub struct SceneRenderer {
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct GpuScene {
    vbuf: wgpu::Buffer,
    count: u32,
}

impl GpuScene {
    pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) -> GpuScene {
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mold-scene"),
            size: (scene.verts.len() * std::mem::size_of::<Vertex>()).max(64) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vbuf, 0, bytemuck::cast_slice(&scene.verts));
        GpuScene { vbuf, count: scene.verts.len() as u32 }
    }
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> SceneRenderer {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mold-render"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mold-render-uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mold-render-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mold-render-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mold-render-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mold-render-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        SceneRenderer { pipeline, ubuf, bind_group }
    }

    /// Record a render pass that clears and draws `scene`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        msaa: &wgpu::TextureView,
        resolve: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        scene: Option<&GpuScene>,
        cam: &OrbitCamera,
        aspect: f32,
        clear: [f64; 3],
        look: Look,
    ) {
        let eye = cam.eye();
        let light = (eye - cam.target).normalize_or_zero() + Vec3::new(0.3, -0.2, 0.9);
        let u = Uniforms {
            view_proj: cam.view_proj(aspect).to_cols_array_2d(),
            eye: eye.extend(1.0).to_array(),
            light_dir: light.normalize_or_zero().extend(0.0).to_array(),
            params: [look.explode, if look.clip.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0],
            clip: look.clip.map(|(n, w)| n.extend(w).to_array()).unwrap_or([0.0; 4]),
        };
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&u));
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mold-render-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: msaa,
                depth_slice: None,
                resolve_target: Some(resolve),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: clear[0], g: clear[1], b: clear[2], a: 1.0 }),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(s) = scene {
            if s.count > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, s.vbuf.slice(..));
                pass.draw(0..s.count, 0..1);
            }
        }
    }
}

/// Colour + MSAA + depth targets of one size.
pub struct Targets {
    pub size: [u32; 2],
    pub msaa: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub resolve_tex: wgpu::Texture,
    pub resolve: wgpu::TextureView,
}

impl Targets {
    pub fn new(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat, extra: wgpu::TextureUsages) -> Targets {
        let make = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let rt = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let msaa = make("mold-msaa", format, SAMPLES, rt).create_view(&Default::default());
        let depth = make("mold-depth", DEPTH_FORMAT, SAMPLES, rt).create_view(&Default::default());
        let resolve_tex = make("mold-color", format, 1, rt | extra);
        let resolve = resolve_tex.create_view(&Default::default());
        Targets { size, msaa, depth, resolve_tex, resolve }
    }
}
