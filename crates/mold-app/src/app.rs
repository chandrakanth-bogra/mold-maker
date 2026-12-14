//! The Mold Maker UI (desktop and browser): pick a model and a material,
//! see what can be molded and how, build a mold, look at it apart or cut in
//! half, and save the parts to print. Geometry runs off the UI thread.

use std::collections::VecDeque;

use eframe::egui::{self, Color32, RichText};
use glam::{Mat4, Quat, Vec3};
use mold_core::advice::PrintMat;
use mold_core::mold::{MoldKind, MoldSettings};
use mold_core::presets::Presets;
use mold_core::{io, samples, Mesh};
use mold_render::{views, Scene};

use crate::job::{JobRequest, JobResult, ModelSource, WireFinding, WireMold};
use crate::port::JobPort;
use crate::viewer::Viewer;

const GREEN: Color32 = Color32::from_rgb(110, 200, 120);
const AMBER: Color32 = Color32::from_rgb(240, 175, 60);
const RED: Color32 = Color32::from_rgb(235, 90, 80);

/// A small coloured mark (the default fonts lack the tick and warning glyphs).
fn dot(ui: &mut egui::Ui, color: Color32, square: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let c = rect.center();
    if square {
        ui.painter().rect_filled(egui::Rect::from_center_size(c, egui::vec2(9.0, 9.0)), 2.0, color);
    } else {
        ui.painter().circle_filled(c, 4.5, color);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Check,
    Mold,
}

/// Scripted steps, for screenshots and demos (`--script` on desktop,
/// `#script=` in the browser).
#[derive(Debug, Clone)]
pub enum Step {
    Sample(String),
    Open(String),
    Material(String),
    Printer(String),
    Print(String),
    Build(String),
    View(View),
    Explode(f32),
    Section(Option<f32>),
    Cast(bool),
    Turn(f32, f32),
    Wait(u32),
    Tune(String, String),
    Shot(String),
    Quit,
}

pub fn parse_script(s: &str) -> Result<VecDeque<Step>, String> {
    let mut out = VecDeque::new();
    for cmd in s.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let mut it = cmd.split_whitespace();
        let word = it.next().unwrap_or_default();
        let arg = it.collect::<Vec<_>>().join(" ");
        let num = |a: &str| a.parse::<f32>().map_err(|_| format!("{cmd}: needs a number"));
        out.push_back(match word {
            "sample" => Step::Sample(arg),
            "open" => Step::Open(arg),
            "material" => Step::Material(arg),
            "printer" => Step::Printer(arg),
            "print" => Step::Print(arg),
            "build" => Step::Build(arg),
            "view" => Step::View(if arg == "check" { View::Check } else { View::Mold }),
            "explode" => Step::Explode(num(&arg)?),
            "section" => Step::Section(if arg == "off" { None } else { Some(num(&arg)?) }),
            "cast" => Step::Cast(arg != "off"),
            "turn" => {
                let v: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                Step::Turn(v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0))
            }
            "wait" => Step::Wait(num(&arg)? as u32),
            "tune" => {
                let mut p = arg.splitn(2, ' ');
                Step::Tune(p.next().unwrap_or_default().to_string(), p.next().unwrap_or_default().to_string())
            }
            "shot" => Step::Shot(arg),
            "quit" => Step::Quit,
            _ => return Err(format!("unknown step {word:?}")),
        });
    }
    Ok(out)
}

/// Saves bytes: a file dialog on desktop, a download in the browser.
pub type SaveFn = Box<dyn Fn(&str, Vec<u8>)>;

pub struct MoldApp {
    viewer: Option<Viewer>,
    port: Box<dyn JobPort>,
    presets: Presets,
    save: SaveFn,
    backend_label: String,

    model_key: u64,
    model_src: Option<ModelSource>,
    model_sent_key: u64,
    model_name: String,
    model: Option<Mesh>,
    check: Option<JobResult>,
    mold: Option<(WireMold, Vec<Mesh>)>,
    mold_error: Option<String>,

    material: String,
    printer: String,
    print_mat: PrintMat,
    want_kind: Option<MoldKind>,
    /// Hand-set mold settings (the Adjust panel); None = automatic.
    tune: Option<MoldSettings>,
    open_adjust: bool,

    view: View,
    explode: f32,
    section: Option<f32>,
    show_cast: bool,
    scene_dirty: bool,

    next_id: u64,
    in_flight: Option<(u64, f64)>,
    pending: Option<JobRequest>,
    status: String,
    last_millis: f64,

    script: VecDeque<Step>,
    wait_frames: u32,
    shot_pending: bool,
    shot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// a file picked in the browser arrives here
    pub incoming: std::rc::Rc<std::cell::RefCell<Option<(String, Vec<u8>)>>>,
}

impl MoldApp {
    pub fn new(port: Box<dyn JobPort>, save: SaveFn, backend_label: &str) -> MoldApp {
        MoldApp {
            viewer: None,
            port,
            presets: Presets::builtin(),
            save,
            backend_label: backend_label.into(),
            model_key: 0,
            model_src: None,
            model_sent_key: 0,
            model_name: String::new(),
            model: None,
            check: None,
            mold: None,
            mold_error: None,
            material: "epoxy".into(),
            printer: "bambu_x1".into(),
            print_mat: PrintMat::Pla,
            want_kind: None,
            tune: None,
            open_adjust: false,
            view: View::Check,
            explode: 0.6,
            section: None,
            show_cast: true,
            scene_dirty: false,
            next_id: 1,
            in_flight: None,
            pending: None,
            status: "Open an STL or try a sample.".into(),
            last_millis: 0.0,
            script: VecDeque::new(),
            wait_frames: 0,
            shot_pending: false,
            shot_done: Default::default(),
            incoming: Default::default(),
        }
    }

    pub fn with_script(mut self, script: VecDeque<Step>) -> MoldApp {
        self.script = script;
        self
    }

    pub fn busy(&self) -> bool {
        self.in_flight.is_some() || self.pending.is_some()
    }

    // ----- jobs -----

    pub fn load(&mut self, src: ModelSource) {
        self.model_key += 1;
        self.model_name = match &src {
            ModelSource::Stl { name, .. } => name.clone(),
            ModelSource::Sample(id) => samples::SAMPLES.iter().find(|s| s.id == id).map(|s| s.name.to_string()).unwrap_or_default(),
        };
        self.model_src = Some(src);
        self.model = None;
        self.check = None;
        self.mold = None;
        self.mold_error = None;
        self.want_kind = None;
        self.tune = None;
        self.view = View::Check;
        self.section = None;
        if let Some(v) = &mut self.viewer {
            v.clear();
            v.reframe = true;
        }
        self.request(None);
    }

    fn request(&mut self, kind: Option<MoldKind>) {
        if self.model_src.is_none() {
            return;
        }
        let req = JobRequest {
            id: self.next_id,
            model_key: self.model_key,
            model: None,
            material: self.material.clone(),
            printer: self.printer.clone(),
            print_mat: self.print_mat.id().into(),
            kind: kind.map(|k| k.id().to_string()),
            tune: self.tune.clone(),
        };
        self.next_id += 1;
        self.status = match kind {
            Some(k) => format!("Building the {} mold…", k.label().to_lowercase()),
            None => "Checking the model…".into(),
        };
        if self.in_flight.is_some() {
            self.pending = Some(req);
        } else {
            self.send_now(req);
        }
    }

    /// Settings changed: re-check, and rebuild the mold on screen.
    fn settings_changed(&mut self) {
        // new material or printer: go back to its own sizes
        self.tune = None;
        let k = self.mold.as_ref().and_then(|(m, _)| MoldKind::from_id(&m.kind)).or(self.want_kind);
        self.request(k);
    }

    fn send_now(&mut self, mut req: JobRequest) {
        if self.model_sent_key != req.model_key {
            req.model = self.model_src.clone();
            self.model_sent_key = req.model_key;
        }
        self.in_flight = Some((req.id, crate::job::now_ms()));
        self.port.send(req);
    }

    fn take_results(&mut self) {
        while let Some(r) = self.port.poll() {
            if self.in_flight.map(|f| f.0) == Some(r.id) {
                self.in_flight = None;
            }
            if r.model_key == self.model_key {
                self.apply(r);
            }
            if self.in_flight.is_none() {
                if let Some(p) = self.pending.take() {
                    self.send_now(p);
                }
            }
        }
    }

    fn apply(&mut self, mut r: JobResult) {
        self.last_millis = r.millis;
        if let Some(e) = r.error.take() {
            self.status = format!("Couldn't read the model: {e}");
            if self.model.is_none() {
                self.model_sent_key = 0;
            }
            return;
        }
        if !r.model_name.is_empty() {
            self.model_name = r.model_name.clone();
        }
        if let Some(m) = r.model.take() {
            self.model = Some(m.to_mesh());
        }
        let built = r.mold.take();
        self.mold_error = r.mold_error.take();
        match built {
            Some(m) => {
                let meshes = m.parts.iter().map(|p| p.mesh.to_mesh()).collect();
                self.want_kind = MoldKind::from_id(&m.kind);
                self.mold = Some((m, meshes));
                if self.view != View::Mold {
                    self.view = View::Mold;
                    if let Some(v) = &mut self.viewer {
                        v.reframe = true;
                    }
                }
            }
            None if self.mold_error.is_some() => self.mold = None,
            None => {}
        }
        self.status = match (&self.mold_error, &self.mold) {
            (Some(e), _) => format!("That mold didn't build: {e}"),
            (None, Some((m, _))) => format!(
                "{} ready in {:.1} s",
                MoldKind::from_id(&m.kind).map(|k| k.label()).unwrap_or(""),
                r.millis / 1000.0
            ),
            _ => format!("Checked in {:.1} s", r.millis / 1000.0),
        };
        self.check = Some(r);
        self.scene_dirty = true;
    }

    // ----- scene -----

    fn build_scene(&self) -> Scene {
        let mut s = Scene::new();
        match (self.view, &self.mold) {
            (View::Mold, Some((m, meshes))) => {
                let bounds = meshes.iter().filter_map(|m| m.aabb()).reduce(|a, b| a.union(&b));
                for (p, mesh) in m.parts.iter().zip(meshes) {
                    if p.role == 3 && !self.show_cast {
                        continue;
                    }
                    let d = Vec3::from_array(p.explode);
                    let off = match (d.try_normalize(), &bounds) {
                        (Some(d), Some(b)) => {
                            let size = b.max - b.min;
                            d * (size.dot(d.abs()) * 0.45 + 6.0)
                        }
                        _ => Vec3::ZERO,
                    };
                    let c = p.color;
                    s.add_part(mesh, Mat4::IDENTITY, off, |_| c);
                }
            }
            _ => {
                if let (Some(model), Some(c)) = (&self.model, &self.check) {
                    let q = Quat::from_rotation_arc(Vec3::from_array(c.best_axis).normalize_or_zero(), Vec3::Z);
                    let center = model.aabb().map(|b| b.center()).unwrap_or_default();
                    let xf = Mat4::from_quat(q) * Mat4::from_translation(-center);
                    s.add_with(model, xf, |t| match c.face_class.get(t) {
                        Some(0) => views::C_UPPER,
                        Some(1) => views::C_LOWER,
                        Some(2) => views::C_LOWDRAFT,
                        Some(3) => views::C_UNDERCUT,
                        Some(4) => views::C_THIN,
                        _ => [0.7, 0.7, 0.7],
                    });
                } else if let Some(model) = &self.model {
                    s.add(model, Mat4::IDENTITY, [0.75, 0.75, 0.78]);
                }
            }
        }
        s
    }

    /// Turn the view to look straight at the cut face.
    fn face_cut(&mut self) {
        if let Some(v) = &mut self.viewer {
            v.camera.yaw = -std::f32::consts::FRAC_PI_2;
            v.camera.pitch = v.camera.pitch.clamp(0.15, 0.45);
            v.reframe = true;
        }
    }

    fn update_look(&mut self) {
        let Some(v) = &mut self.viewer else { return };
        let in_mold = self.view == View::Mold && self.mold.is_some();
        v.look.explode = if in_mold { self.explode } else { 0.0 };
        v.look.clip = match (self.section, in_mold, &self.mold) {
            (Some(t), true, Some((_, meshes))) => {
                let b = meshes.iter().filter_map(|m| m.aabb()).reduce(|a, b| a.union(&b));
                b.map(|b| (Vec3::NEG_Y, -(b.min.y + (b.max.y - b.min.y) * t)))
            }
            (Some(t), false, _) => self.model.as_ref().and_then(|m| m.aabb()).map(|b| {
                let h = (b.max - b.min).length() * 0.5;
                (Vec3::NEG_Y, -(-h + 2.0 * h * t))
            }),
            _ => None,
        };
    }

    // ----- script -----

    fn run_script(&mut self, ctx: &egui::Context) {
        if self.shot_pending {
            return;
        }
        if self.wait_frames > 0 {
            self.wait_frames -= 1;
            ctx.request_repaint();
            return;
        }
        if self.busy() {
            return;
        }
        let Some(step) = self.script.pop_front() else { return };
        ctx.request_repaint();
        match step {
            Step::Sample(id) => self.load(ModelSource::Sample(id)),
            Step::Open(path) => match std::fs::read(&path) {
                Ok(bytes) => self.load(ModelSource::Stl { name: path.rsplit('/').next().unwrap_or(&path).into(), bytes }),
                Err(e) => self.status = format!("Couldn't open {path}: {e}"),
            },
            Step::Material(m) => {
                self.material = m;
                self.settings_changed();
            }
            Step::Printer(p) => {
                self.printer = p;
                self.fix_print_mat();
                self.settings_changed();
            }
            Step::Print(p) => {
                if let Some(pm) = PrintMat::from_id(&p) {
                    self.print_mat = pm;
                    self.settings_changed();
                }
            }
            Step::Build(k) => {
                if let Some(k) = MoldKind::from_id(&k) {
                    self.want_kind = Some(k);
                    self.request(Some(k));
                }
            }
            Step::Tune(name, val) => {
                let base = self.mold.as_ref().map(|(m, _)| m.settings.clone());
                if let Some(t) = self.tune.clone().or(base) {
                    let mut t = t;
                    let f = val.parse::<f32>().unwrap_or(0.0);
                    match name.as_str() {
                        "wall" => t.wall = f,
                        "shell" => t.shell = f,
                        "silicone" => t.silicone = f,
                        "gap" => t.clearance = f,
                        "key" => t.key_radius = f,
                        "pour" => t.sprue_radius = f,
                        "funnel" => t.funnel_radius = f,
                        "vents" => t.max_vents = f as usize,
                        "ventsize" => t.vent_radius = f,
                        "shrink" => t.shrink_pct = f,
                        "flange" => t.flange = f,
                        "pull" => {
                            t.pull = PULLS.iter().find(|p| p.0.to_lowercase().contains(&val.to_lowercase())).and_then(|p| p.1)
                        }
                        _ => {}
                    }
                    self.tune = Some(t);
                    self.open_adjust = true;
                }
            }
            Step::View(v) => {
                self.view = v;
                self.scene_dirty = true;
                if let Some(vw) = &mut self.viewer {
                    vw.reframe = true;
                }
            }
            Step::Explode(e) => self.explode = e,
            Step::Section(s) => {
                let was_off = self.section.is_none();
                self.section = s;
                if was_off && s.is_some() {
                    self.face_cut();
                }
            }
            Step::Cast(c) => {
                self.show_cast = c;
                self.scene_dirty = true;
            }
            Step::Turn(yaw, pitch) => {
                if let Some(v) = &mut self.viewer {
                    v.camera.yaw = yaw;
                    v.camera.pitch = pitch;
                    v.reframe = true;
                }
            }
            Step::Wait(n) => self.wait_frames = n,
            Step::Shot(path) => {
                self.shot_pending = true;
                // two frames so the last change is on screen
                self.script.push_front(Step::Wait(2));
                self.take_shot(ctx, path);
            }
            Step::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_shot(&mut self, ctx: &egui::Context, path: String) {
        let ctx2 = ctx.clone();
        let done = self.shot_done.clone();
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let mut buf = image::RgbaImage::new(w as u32, h as u32);
            for (i, px) in img.pixels().iter().enumerate() {
                buf.as_mut()[i * 4..i * 4 + 4].copy_from_slice(&px.to_array());
            }
            if let Err(e) = buf.save(&path) {
                eprintln!("screenshot {path}: {e}");
            } else {
                println!("saved {path}");
            }
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            ctx2.request_repaint();
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn take_shot(&mut self, _ctx: &egui::Context, _path: String) {
        self.shot_done.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn fix_print_mat(&mut self) {
        if let Some(pr) = self.presets.printer(&self.printer) {
            if self.print_mat.tech() != pr.tech {
                self.print_mat = PrintMat::default_for(pr.tech);
            }
        }
    }

    // ----- UI -----

    fn findings(ui: &mut egui::Ui, list: &[WireFinding], show_info: bool) {
        for f in list {
            if f.level == 0 && !show_info {
                continue;
            }
            let col = match f.level {
                2 => RED,
                1 => AMBER,
                _ => ui.visuals().weak_text_color(),
            };
            ui.horizontal_wrapped(|ui| {
                dot(ui, col, false);
                ui.label(&f.text);
            });
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Mold Maker");
            ui.weak(&self.backend_label);
        });
        ui.add_space(4.0);

        // model
        ui.horizontal(|ui| {
            if ui.button("Open STL…").clicked() {
                self.open_dialog();
            }
            egui::ComboBox::from_id_salt("sample")
                .selected_text("Try a sample")
                .width(150.0)
                .show_ui(ui, |ui| {
                    for s in &samples::SAMPLES {
                        if ui.selectable_label(false, s.name).on_hover_text(s.tests).clicked() {
                            self.load(ModelSource::Sample(s.id.into()));
                        }
                    }
                });
        });
        if let Some(c) = &self.check {
            ui.label(RichText::new(&self.model_name).strong());
            ui.weak(format!(
                "{:.1} × {:.1} × {:.1} mm · {} triangles",
                c.size[0], c.size[1], c.size[2], c.triangles
            ));
        } else if !self.model_name.is_empty() {
            ui.label(RichText::new(&self.model_name).strong());
        }
        ui.separator();

        // material and printer
        let mut changed = false;
        let mat_name = self.presets.material(&self.material).map(|m| m.name.clone()).unwrap_or_default();
        egui::ComboBox::from_label("Cast material").selected_text(mat_name).width(190.0).show_ui(ui, |ui| {
            let mut family = String::new();
            for m in &self.presets.materials {
                if m.family != family {
                    family = m.family.clone();
                    ui.label(RichText::new(&family).small().weak());
                }
                if ui.selectable_label(self.material == m.id, &m.name).clicked() && self.material != m.id {
                    self.material = m.id.clone();
                    changed = true;
                }
            }
        });
        let pr_name = self.presets.printer(&self.printer).map(|p| p.name.clone()).unwrap_or_default();
        egui::ComboBox::from_label("Printer").selected_text(pr_name).width(190.0).show_ui(ui, |ui| {
            for p in &self.presets.printers {
                if ui.selectable_label(self.printer == p.id, &p.name).clicked() && self.printer != p.id {
                    self.printer = p.id.clone();
                    changed = true;
                }
            }
        });
        self.fix_print_mat();
        let tech = self.presets.printer(&self.printer).map(|p| p.tech);
        egui::ComboBox::from_label("Printed in").selected_text(self.print_mat.label()).width(190.0).show_ui(ui, |ui| {
            for pm in PrintMat::ALL.into_iter().filter(|pm| Some(pm.tech()) == tech) {
                if ui.selectable_label(self.print_mat == pm, pm.label()).clicked() && self.print_mat != pm {
                    self.print_mat = pm;
                    changed = true;
                }
            }
        });
        if changed {
            self.settings_changed();
        }
        ui.separator();

        let Some(c) = self.check.clone() else {
            ui.weak("Load a model to see what it needs.");
            return;
        };

        // check
        let vcol = match c.verdict {
            0 | 1 => GREEN,
            2 => AMBER,
            _ => RED,
        };
        ui.label(RichText::new(&c.verdict_label).color(vcol).strong());
        Self::findings(ui, &c.findings, false);
        ui.add_space(6.0);

        // mold types
        ui.label(RichText::new("Mold types, best first").strong());
        if c.verdict >= 3 {
            ui.label(RichText::new("Fix the model first (see above), then these open up").weak());
        }
        let current = self.mold.as_ref().map(|(m, _)| m.kind.clone());
        for row in &c.ranking {
            let Some(kind) = MoldKind::from_id(&row.kind) else { continue };
            ui.horizontal(|ui| {
                let col = if c.verdict >= 3 {
                    Color32::GRAY
                } else if !row.works {
                    RED
                } else if row.warnings > 0 {
                    AMBER
                } else {
                    GREEN
                };
                dot(ui, col, false);
                let selected = current.as_deref() == Some(kind.id());
                let resp = ui.add_enabled(
                    row.works && c.verdict < 3,
                    egui::Button::selectable(selected, kind.label()),
                );
                let resp = match &row.reason {
                    Some(r) => resp.on_hover_text(r).on_disabled_hover_text(r),
                    None => resp,
                };
                if resp.clicked() {
                    self.want_kind = Some(kind);
                    self.request(Some(kind));
                }
            });
        }
        if let Some(e) = &self.mold_error {
            ui.colored_label(RED, e);
        }

        // mold details
        if let Some((m, meshes)) = &self.mold {
            ui.separator();
            let mat = self.presets.material(&self.material);
            ui.label(RichText::new(MoldKind::from_id(&m.kind).map(|k| k.label()).unwrap_or("")).strong());
            let mut amounts = format!("About {:.0} g of {}", m.cast_g, mat.map(|m| m.name.as_str()).unwrap_or("cast"));
            if m.silicone_g > 0.5 {
                amounts += &format!(" and {:.0} g of silicone", m.silicone_g);
            }
            ui.label(amounts);
            for w in &m.warnings {
                ui.horizontal_wrapped(|ui| {
                    dot(ui, AMBER, false);
                    ui.label(w);
                });
            }
            Self::findings(ui, &m.advice, true);
            egui::CollapsingHeader::new("How it's made").default_open(false).show(ui, |ui| {
                for n in &m.notes {
                    ui.horizontal_wrapped(|ui| {
                        dot(ui, ui.visuals().weak_text_color(), false);
                        ui.label(n);
                    });
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Parts to print").strong());
            let base = self.model_name.to_lowercase().replace([' ', '.'], "_");
            let mut save_all = false;
            for (p, mesh) in m.parts.iter().zip(meshes) {
                if p.role == 3 {
                    continue;
                }
                ui.horizontal(|ui| {
                    let [r, g, b] = p.color.map(|x| (x * 255.0) as u8);
                    dot(ui, Color32::from_rgb(r, g, b), true);
                    ui.label(&p.name);
                    if p.role == 2 {
                        ui.weak("(poured)");
                    } else if ui.small_button("Save STL").clicked() {
                        let file = format!("{base}_{}.stl", p.name.to_lowercase().replace([' ', ',', '(', ')'], "_"));
                        (self.save)(&file, io::stl_bytes(mesh));
                    }
                });
            }
            if ui.button("Save all parts").clicked() {
                save_all = true;
            }
            if save_all {
                for (p, mesh) in m.parts.iter().zip(meshes).filter(|(p, _)| p.role < 2) {
                    let file = format!("{base}_{}.stl", p.name.to_lowercase().replace([' ', ',', '(', ')'], "_"));
                    (self.save)(&file, io::stl_bytes(mesh));
                }
            }
        }
        self.adjust_ui(ui);
    }

    /// The Adjust panel: every size the mold was built with, editable.
    fn adjust_ui(&mut self, ui: &mut egui::Ui) {
        let Some((m, _)) = &self.mold else { return };
        let Some(kind) = MoldKind::from_id(&m.kind) else { return };
        let used = m.settings.clone();
        ui.separator();
        let mut rebuild = false;
        let mut reset = false;
        egui::CollapsingHeader::new(RichText::new("Adjust this mold").strong())
            .id_salt("adjust")
            .default_open(self.tune.is_some())
            .open(std::mem::take(&mut self.open_adjust).then_some(true))
            .show(ui, |ui| {
                let t = self.tune.get_or_insert_with(|| used.clone());
                let block_like = matches!(kind, MoldKind::Block | MoldKind::Contoured | MoldKind::MultiPart | MoldKind::OpenFace);
                let shelled = matches!(kind, MoldKind::Shell | MoldKind::Mother);
                let silicone = matches!(kind, MoldKind::PourBox | MoldKind::Mother);
                let mut changed = false;
                let mut row = |ui: &mut egui::Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str| {
                    ui.horizontal(|ui| {
                        changed |= ui
                            .add(egui::Slider::new(v, range).suffix(suffix).max_decimals(1))
                            .changed();
                        ui.label(label);
                    });
                };
                if block_like || kind == MoldKind::PourBox {
                    row(ui, "Wall", &mut t.wall, 3.0..=40.0, " mm");
                }
                if shelled {
                    row(ui, "Shell", &mut t.shell, 1.2..=10.0, " mm");
                    row(ui, "Flange", &mut t.flange, 5.0..=30.0, " mm");
                    row(ui, "Bolt hole", &mut t.bolt_d, 2.0..=8.0, " mm");
                }
                if silicone {
                    row(ui, "Silicone", &mut t.silicone, 2.0..=20.0, " mm");
                }
                if kind != MoldKind::OpenFace {
                    row(ui, "Key size", &mut t.key_radius, 1.0..=8.0, " mm");
                    row(ui, "Fit gap", &mut t.clearance, 0.0..=1.0, " mm");
                }
                row(ui, "Pour hole", &mut t.sprue_radius, 0.0..=10.0, " mm");
                row(ui, "Funnel", &mut t.funnel_radius, 2.0..=25.0, " mm");
                let mut nv = t.max_vents as f32;
                row(ui, "Most vents", &mut nv, 0.0..=8.0, "");
                t.max_vents = nv.round() as usize;
                row(ui, "Vent size", &mut t.vent_radius, 0.3..=3.0, " mm");
                row(ui, "Shrink", &mut t.shrink_pct, 0.0..=5.0, " %");
                ui.horizontal(|ui| {
                    let cur = pull_label(t.pull);
                    egui::ComboBox::from_id_salt("pull")
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for p in PULLS {
                                if ui.selectable_label(cur == p.0, p.0).clicked() && cur != p.0 {
                                    t.pull = p.1;
                                    changed = true;
                                }
                            }
                        });
                    ui.label("Pull direction");
                });
                let _ = changed;
                ui.horizontal(|ui| {
                    rebuild = ui.button("Rebuild").clicked();
                    reset = ui.button("Back to automatic").clicked();
                });
                ui.weak("Sizes start from the material and printer. Rebuild to apply.");
            });
        if reset {
            self.tune = None;
            self.request(Some(kind));
        } else if rebuild {
            self.request(Some(kind));
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let before = self.view;
            ui.selectable_value(&mut self.view, View::Check, "Check");
            ui.add_enabled_ui(self.mold.is_some(), |ui| {
                ui.selectable_value(&mut self.view, View::Mold, "Mold");
            });
            if before != self.view {
                self.scene_dirty = true;
                if let Some(v) = &mut self.viewer {
                    v.reframe = true;
                }
            }
            ui.separator();
            if self.view == View::Mold && self.mold.is_some() {
                ui.add(egui::Slider::new(&mut self.explode, 0.0..=1.5).text("apart"));
                if ui.checkbox(&mut self.show_cast, "cast").changed() {
                    self.scene_dirty = true;
                }
            }
            let mut on = self.section.is_some();
            if ui.checkbox(&mut on, "cut in half").changed() {
                self.section = on.then_some(0.5);
                if on {
                    self.face_cut();
                }
            }
            if let Some(t) = &mut self.section {
                ui.add(egui::Slider::new(t, 0.0..=1.0).show_value(false));
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                if let Some(v) = &mut self.viewer {
                    v.reframe = true;
                }
            }
            if self.view == View::Check && self.check.is_some() {
                ui.separator();
                for (c, t) in [
                    (views::C_UPPER, "top half"),
                    (views::C_LOWER, "bottom half"),
                    (views::C_LOWDRAFT, "little draft"),
                    (views::C_UNDERCUT, "undercut"),
                    (views::C_THIN, "thin"),
                ] {
                    let [r, g, b] = c.map(|x| (x * 255.0) as u8);
                    dot(ui, Color32::from_rgb(r, g, b), true);
                    ui.weak(t);
                }
            }
        });
    }

    fn viewport(&mut self, ui: &mut egui::Ui, rs: &egui_wgpu::RenderState) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let Some(v) = &mut self.viewer else { return };
        let d = response.drag_delta();
        let pan = ui.input(|i| i.modifiers.shift)
            || response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle);
        if pan {
            v.camera.pan(d.x, d.y);
        } else if response.dragged_by(egui::PointerButton::Primary) {
            v.camera.orbit(d.x, d.y);
        }
        if response.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            if scroll != 0.0 {
                v.camera.zoom(-scroll);
            }
            if zoom != 1.0 {
                v.camera.distance /= zoom;
            }
        }
        if response.double_clicked() {
            v.reframe = true;
        }
        let ppp = ui.ctx().pixels_per_point();
        let px = [(rect.width() * ppp) as u32, (rect.height() * ppp) as u32];
        let tex = v.render(rs, px);
        ui.painter().image(tex, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);

        // status in the corner
        let busy = self.in_flight.is_some();
        let text = self.status.clone();
        let painter = ui.painter().clone();
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), Color32::from_gray(210));
        let pos = rect.left_bottom() + egui::vec2(10.0, -10.0 - galley.size().y);
        painter.rect_filled(
            egui::Rect::from_min_size(pos - egui::vec2(6.0, 4.0), galley.size() + egui::vec2(12.0, 8.0)),
            6.0,
            Color32::from_black_alpha(150),
        );
        let right = pos.x + galley.size().x;
        painter.galley(pos, galley, Color32::WHITE);
        if busy {
            let r = egui::Rect::from_min_size(egui::pos2(right + 14.0, pos.y - 2.0), egui::vec2(16.0, 16.0));
            ui.put(r, egui::Spinner::new());
        }
        if self.model.is_none() && !busy {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Open an STL or try a sample",
                egui::FontId::proportional(18.0),
                Color32::from_gray(150),
            );
        }
    }

    fn open_dialog(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = rfd::FileDialog::new().add_filter("STL", &["stl", "STL"]).pick_file() {
            match std::fs::read(&path) {
                Ok(bytes) => self.load(ModelSource::Stl {
                    name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    bytes,
                }),
                Err(e) => self.status = format!("Couldn't open it: {e}"),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.incoming.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(f) = rfd::AsyncFileDialog::new().add_filter("STL", &["stl", "STL"]).pick_file().await {
                    let bytes = f.read().await;
                    *slot.borrow_mut() = Some((f.file_name(), bytes));
                }
            });
        }
    }
}

impl eframe::App for MoldApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let Some(rs) = frame.wgpu_render_state().cloned() else {
            ui.label("Mold Maker needs WebGPU or a GPU driver for wgpu.");
            return;
        };
        let ctx = ui.ctx().clone();
        if self.viewer.is_none() {
            self.viewer = Some(Viewer::new(&rs));
        }
        if self.shot_done.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.shot_pending = false;
        }
        let picked = self.incoming.borrow_mut().take();
        if let Some((name, bytes)) = picked {
            self.load(ModelSource::Stl { name, bytes });
        }
        // files dropped on the window
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            let name = f.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "model.stl".into());
            #[cfg(not(target_arch = "wasm32"))]
            match f.bytes() {
                Ok(bytes) => self.load(ModelSource::Stl { name, bytes }),
                Err(e) => self.status = format!("Couldn't read {name}: {e}"),
            }
            #[cfg(target_arch = "wasm32")]
            {
                let slot = self.incoming.clone();
                let ctx2 = ctx.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(bytes) = f.bytes_async().await {
                        *slot.borrow_mut() = Some((name, bytes));
                        ctx2.request_repaint();
                    }
                });
            }
        }
        self.take_results();
        self.run_script(&ctx);
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        egui::Panel::left("controls").default_size(330.0).resizable(true).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.controls(ui));
        });
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        if self.scene_dirty {
            self.scene_dirty = false;
            let scene = self.build_scene();
            if let Some(v) = &mut self.viewer {
                v.set_scene(&rs, scene, false);
            }
        }
        self.update_look();
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.viewport(ui, &rs));
    }
}

const PULLS: [(&str, Option<Vec3>); 7] = [
    ("Automatic (best)", None),
    ("Up (+Z)", Some(Vec3::Z)),
    ("Down (-Z)", Some(Vec3::NEG_Z)),
    ("Right (+X)", Some(Vec3::X)),
    ("Left (-X)", Some(Vec3::NEG_X)),
    ("Back (+Y)", Some(Vec3::Y)),
    ("Front (-Y)", Some(Vec3::NEG_Y)),
];

fn pull_label(p: Option<Vec3>) -> &'static str {
    PULLS
        .iter()
        .find(|(_, v)| match (v, p) {
            (None, None) => true,
            (Some(a), Some(b)) => a.distance(b) < 1e-3,
            _ => false,
        })
        .map(|x| x.0)
        .unwrap_or("Custom")
}
