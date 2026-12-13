//! Offscreen wgpu mesh viewer shown inside egui as a texture.
//!
//! Each frame the mesh is drawn (4x MSAA, depth tested, flat shaded) into an
//! offscreen texture that egui then paints like any image. Keeping our own
//! render pass avoids depending on egui's pass layout.

use eframe::egui;
use egui_wgpu::wgpu;
use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{Mat4, Vec3};
use mold_core::Mesh;

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    base_color: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn { @location(0) pos: vec3<f32>, @location(1) normal: vec3<f32> };
struct VsOut { @builtin(position) clip: vec4<f32>, @location(0) normal: vec3<f32> };

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.normal = v.normal;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(i.normal);
    let key = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.4, -0.3, 0.6))), 0.0) * 0.35;
    let light = 0.22 + 0.7 * key + fill;
    return vec4<f32>(u.base_color.rgb * light, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    light_dir: [f32; 4],
    base_color: [f32; 4],
}

/// Orbit camera around `target`.
#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self { target: Vec3::ZERO, distance: 100.0, yaw: 0.7, pitch: 0.5 }
    }
}

impl OrbitCamera {
    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * cy, cp * sy, sp) * self.distance
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let view = look_at_mat4(self.eye(), self.target, Vec3::Z);
        let near = (self.distance * 0.01).max(0.01);
        let far = self.distance * 20.0;
        directx::perspective(40f32.to_radians(), aspect, near, far) * view
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-1.55, 1.55);
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.002).exp()).max(0.1);
    }

    /// Pan in the view plane.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let fwd = (self.target - self.eye()).normalize_or_zero();
        let right = fwd.cross(Vec3::Z).normalize_or_zero();
        let up = right.cross(fwd);
        let k = self.distance * 0.0015;
        self.target += (-right * dx + up * dy) * k;
    }

    pub fn frame(&mut self, mesh: &Mesh) {
        if let Some(b) = mesh.aabb() {
            self.target = b.center();
            self.distance = b.size().length().max(1.0) * 1.6;
        }
    }
}

struct GpuMesh {
    vbuf: wgpu::Buffer,
    vertex_count: u32,
}

struct Target {
    size: [u32; 2],
    msaa_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    resolve_view: wgpu::TextureView,
    tex_id: egui::TextureId,
}

pub struct Viewer {
    pipeline: wgpu::RenderPipeline,
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    mesh: Option<GpuMesh>,
    target: Option<Target>,
    pub camera: OrbitCamera,
}

impl Viewer {
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mold-viewer"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mold-viewer-uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mold-viewer-bgl"),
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
            label: Some("mold-viewer-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mold-viewer-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mold-viewer-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None, // STL winding is often inconsistent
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
                targets: &[Some(COLOR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, ubuf, bind_group, mesh: None, target: None, camera: OrbitCamera::default() }
    }

    /// Upload a mesh (flat shaded: one normal per face) and frame the camera on it.
    pub fn set_mesh(&mut self, rs: &egui_wgpu::RenderState, mesh: &Mesh) {
        let mut verts = Vec::with_capacity(mesh.triangles.len() * 3);
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero().to_array();
            for p in [a, b, c] {
                verts.push(Vertex { pos: p.to_array(), normal: n });
            }
        }
        let vbuf = rs.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mold-viewer-vertices"),
            size: (verts.len() * std::mem::size_of::<Vertex>()).max(16) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        rs.queue.write_buffer(&vbuf, 0, bytemuck::cast_slice(&verts));
        self.mesh = Some(GpuMesh { vbuf, vertex_count: verts.len() as u32 });
        self.camera.frame(mesh);
    }

    fn ensure_target(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) -> &Target {
        if self.target.as_ref().map(|t| t.size) != Some(size) {
            let make = |label, format, samples, usage| {
                rs.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: size[0],
                            height: size[1],
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let rt = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let msaa_view = make("mold-viewer-msaa", COLOR_FORMAT, SAMPLES, rt);
            let depth_view = make("mold-viewer-depth", DEPTH_FORMAT, SAMPLES, rt);
            let resolve_view = make(
                "mold-viewer-color",
                COLOR_FORMAT,
                1,
                rt | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let mut renderer = rs.renderer.write();
            let tex_id = match self.target.take() {
                Some(old) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &rs.device,
                        &resolve_view,
                        wgpu::FilterMode::Linear,
                        old.tex_id,
                    );
                    old.tex_id
                }
                None => renderer.register_native_texture(
                    &rs.device,
                    &resolve_view,
                    wgpu::FilterMode::Linear,
                ),
            };
            self.target = Some(Target { size, msaa_view, depth_view, resolve_view, tex_id });
        }
        self.target.as_ref().expect("target just created")
    }

    /// Render the current mesh at `size` pixels and return the egui texture to paint.
    pub fn render(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) -> egui::TextureId {
        let size = [size[0].max(1), size[1].max(1)];
        let aspect = size[0] as f32 / size[1] as f32;
        let uniforms = Uniforms {
            view_proj: self.camera.view_proj(aspect).to_cols_array_2d(),
            light_dir: (self.camera.eye() - self.camera.target + Vec3::Z * self.camera.distance)
                .normalize_or_zero()
                .extend(0.0)
                .to_array(),
            base_color: [0.80, 0.62, 0.40, 1.0],
        };
        rs.queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&uniforms));

        self.ensure_target(rs, size);
        let target = self.target.as_ref().expect("target exists");
        let mut enc = rs.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mold-viewer-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&target.resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.11, g: 0.12, b: 0.14, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(mesh) = &self.mesh {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vbuf.slice(..));
                pass.draw(0..mesh.vertex_count, 0..1);
            }
        }
        rs.queue.submit([enc.finish()]);
        target.tex_id
    }
}
