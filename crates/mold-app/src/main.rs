//! mold-maker desktop app: open an STL, look at it, set mold options, generate.
//!
//! Run: `cargo run -p mold-app --release -- path/to/model.stl` (path optional).

mod viewer;

use std::path::PathBuf;

use eframe::egui;
use mold_core::mold::parting::PullAxis;
use mold_core::{generate_mold, io, Mesh, MoldSettings, NullBackend};

use viewer::Viewer;

fn main() -> eframe::Result {
    let initial = std::env::args().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Mold Maker")
            .with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "mold-maker",
        options,
        Box::new(move |cc| {
            let rs = cc
                .wgpu_render_state
                .as_ref()
                .ok_or("mold-maker needs the wgpu renderer")?;
            let mut app = MoldApp::new(Viewer::new(rs));
            if let Some(path) = initial {
                app.load(rs, path);
            }
            Ok(Box::new(app))
        }),
    )
}

struct MoldApp {
    viewer: Viewer,
    model: Option<Mesh>,
    path: Option<PathBuf>,
    settings: MoldSettings,
    status: String,
}

impl MoldApp {
    fn new(viewer: Viewer) -> Self {
        Self {
            viewer,
            model: None,
            path: None,
            settings: MoldSettings::default(),
            status: "Open an STL to start.".into(),
        }
    }

    fn load(&mut self, rs: &egui_wgpu::RenderState, path: PathBuf) {
        match io::load_stl(&path) {
            Ok(mesh) => {
                self.viewer.set_mesh(rs, &mesh);
                self.status = format!(
                    "Loaded {} ({} triangles)",
                    path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                    mesh.triangles.len()
                );
                self.model = Some(mesh);
                self.path = Some(path);
            }
            Err(e) => self.status = format!("Could not load {}: {e}", path.display()),
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui, rs: &egui_wgpu::RenderState) {
        ui.heading("Mold Maker");
        ui.separator();

        if ui.button("Open STL…").clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter("STL", &["stl", "STL"]).pick_file() {
                self.load(rs, path);
            }
        }

        if let Some(m) = &self.model {
            if let Some(b) = m.aabb() {
                let s = b.size();
                ui.label(format!("Size: {:.1} × {:.1} × {:.1}", s.x, s.y, s.z));
            }
            ui.label(format!("Triangles: {}", m.triangles.len()));
        }

        ui.separator();
        ui.label("Mold settings");
        let s = &mut self.settings;
        ui.add(egui::Slider::new(&mut s.wall, 2.0..=30.0).text("wall (mm)"));

        let axis_label = match s.axis {
            None => "Auto",
            Some(PullAxis::X) => "X",
            Some(PullAxis::Y) => "Y",
            Some(PullAxis::Z) => "Z",
        };
        egui::ComboBox::from_label("pull axis")
            .selected_text(axis_label)
            .show_ui(ui, |ui| {
                for (label, value) in [
                    ("Auto", None),
                    ("X", Some(PullAxis::X)),
                    ("Y", Some(PullAxis::Y)),
                    ("Z", Some(PullAxis::Z)),
                ] {
                    if ui.selectable_label(axis_label == label, label).clicked() {
                        s.axis = value;
                    }
                }
            });

        ui.add(egui::Slider::new(&mut s.keys.count, 0..=4).text("keys"));
        ui.add(egui::Slider::new(&mut s.keys.radius, 1.0..=8.0).text("key radius"));
        ui.add(egui::Slider::new(&mut s.keys.clearance, 0.0..=0.6).text("clearance"));
        ui.add(egui::Slider::new(&mut s.pour.radius, 1.0..=10.0).text("pour radius"));
        ui.add(egui::Slider::new(&mut s.vents.radius, 0.5..=3.0).text("vent radius"));

        ui.separator();
        let can_generate = self.model.is_some();
        if ui.add_enabled(can_generate, egui::Button::new("Generate mold")).clicked() {
            if let Some(model) = &self.model {
                // Swap NullBackend for a real kernel once Sculta or manifold is chosen.
                self.status = match generate_mold(&NullBackend, model, &self.settings) {
                    Ok(parts) => format!(
                        "Generated {} parts. Skipped: {}",
                        parts.halves.len(),
                        parts.skipped.join(", ")
                    ),
                    Err(e) => format!("Not yet: {e}"),
                };
            }
        }

        ui.separator();
        ui.label(&self.status);
        ui.add_space(8.0);
        ui.weak("Drag: orbit · Shift/right drag: pan · Scroll: zoom · Double-click: reframe");
    }

    fn viewport(&mut self, ui: &mut egui::Ui, rs: &egui_wgpu::RenderState) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());

        let d = response.drag_delta();
        let pan = ui.input(|i| i.modifiers.shift)
            || response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle);
        if pan {
            self.viewer.camera.pan(d.x, d.y);
        } else if response.dragged_by(egui::PointerButton::Primary) {
            self.viewer.camera.orbit(d.x, d.y);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.viewer.camera.zoom(-scroll);
            }
        }
        if response.double_clicked() {
            if let Some(m) = &self.model {
                self.viewer.camera.frame(m);
            }
        }

        let ppp = ui.ctx().pixels_per_point();
        let px = [(rect.width() * ppp) as u32, (rect.height() * ppp) as u32];
        let tex = self.viewer.render(rs, px);
        ui.painter().image(
            tex,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

impl eframe::App for MoldApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let Some(rs) = frame.wgpu_render_state().cloned() else {
            return;
        };
        egui::Panel::left("controls")
            .default_size(280.0)
            .show(ui, |ui| self.side_panel(ui, &rs));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.viewport(ui, &rs));
    }
}
