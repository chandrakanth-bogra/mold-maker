//! The work the UI hands off: load a model, check it for a material, rank the
//! mold types, and optionally build one mold. The same code runs on a native
//! thread (manifold-csg) and in a browser Web Worker (manifold-3d wasm), so
//! the UI never blocks on geometry.

use glam::Vec3;
use mold_core::advice::{advise, rank_kinds, PrintMat};
use mold_core::analysis::{analyze, CheckSettings, FaceClass, Severity, Verdict};
use mold_core::mold::{generate, MoldKind, MoldSettings, PartRole};
use mold_core::presets::Presets;
use mold_core::{io, samples, GeometryBackend, Mesh};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WireMesh {
    pub pos: Vec<f32>,
    pub tri: Vec<u32>,
}

impl From<&Mesh> for WireMesh {
    fn from(m: &Mesh) -> Self {
        WireMesh {
            pos: m.positions.iter().flat_map(|p| p.to_array()).collect(),
            tri: m.triangles.iter().flatten().copied().collect(),
        }
    }
}

impl WireMesh {
    pub fn to_mesh(&self) -> Mesh {
        Mesh {
            positions: self.pos.chunks_exact(3).map(|c| Vec3::new(c[0], c[1], c[2])).collect(),
            triangles: self.tri.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ModelSource {
    Stl { name: String, bytes: Vec<u8> },
    Sample(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRequest {
    pub id: u64,
    /// Changes whenever the model changes; the runner keeps the last model.
    pub model_key: u64,
    /// Needed only the first time a `model_key` is sent.
    pub model: Option<ModelSource>,
    pub material: String,
    pub printer: String,
    pub print_mat: String,
    /// Build this mold type too (else only check and rank).
    pub kind: Option<String>,
    /// Hand-set mold settings; `None` = from the material and printer.
    pub tune: Option<MoldSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireFinding {
    /// 0 info, 1 warning, 2 blocks
    pub level: u8,
    pub text: String,
}

fn wire_findings(v: &[mold_core::analysis::Finding]) -> Vec<WireFinding> {
    v.iter()
        .map(|f| WireFinding {
            level: match f.severity {
                Severity::Info => 0,
                Severity::Warn => 1,
                Severity::Block => 2,
            },
            text: f.text.clone(),
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KindRow {
    pub kind: String,
    pub works: bool,
    pub warnings: usize,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WirePart {
    pub name: String,
    /// 0 printed mold, 1 printed master, 2 poured silicone, 3 the cast
    pub role: u8,
    pub color: [f32; 3],
    pub explode: [f32; 3],
    pub mesh: WireMesh,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireMold {
    pub kind: String,
    pub parts: Vec<WirePart>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    pub advice: Vec<WireFinding>,
    pub cast_g: f32,
    pub silicone_g: f32,
    /// The settings this mold was built with.
    pub settings: MoldSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobResult {
    pub id: u64,
    pub model_key: u64,
    pub error: Option<String>,
    pub model_name: String,
    /// The repaired model, sent once per `model_key`.
    pub model: Option<WireMesh>,
    pub size: [f32; 3],
    pub triangles: usize,
    /// 0 good, 1 repaired, 2 needs flexible, 3 not moldable
    pub verdict: u8,
    pub verdict_label: String,
    pub findings: Vec<WireFinding>,
    pub best_axis: [f32; 3],
    pub undercut_pct: f32,
    /// per triangle: 0 upper, 1 lower, 2 low draft, 3 undercut, 4 thin
    pub face_class: Vec<u8>,
    pub ranking: Vec<KindRow>,
    pub mold: Option<WireMold>,
    pub mold_error: Option<String>,
    pub millis: f64,
}

pub fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        static T0: OnceLock<std::time::Instant> = OnceLock::new();
        T0.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

/// Runs jobs and remembers the last model so it is not sent again.
#[derive(Default)]
pub struct Runner {
    model: Option<(u64, String, Mesh)>,
    sent_key: Option<u64>,
}

impl Runner {
    pub fn run(&mut self, be: &dyn GeometryBackend, req: JobRequest) -> JobResult {
        let t0 = now_ms();
        let mut out = JobResult { id: req.id, model_key: req.model_key, ..Default::default() };
        if let Err(e) = self.run_inner(be, &req, &mut out) {
            out.error = Some(e);
        }
        out.millis = now_ms() - t0;
        out
    }

    fn run_inner(&mut self, be: &dyn GeometryBackend, req: &JobRequest, out: &mut JobResult) -> Result<(), String> {
        if self.model.as_ref().map(|m| m.0) != Some(req.model_key) {
            let src = req.model.as_ref().ok_or("the model was not sent")?;
            let (name, mesh) = match src {
                ModelSource::Stl { name, bytes } => {
                    (name.clone(), io::read_stl(&mut std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?)
                }
                ModelSource::Sample(id) => {
                    let s = samples::SAMPLES.iter().find(|s| s.id == id).ok_or("no such sample")?;
                    (s.name.to_string(), samples::build(be, id).map_err(|e| e.to_string())?)
                }
            };
            self.model = Some((req.model_key, name, mesh));
        }
        let (_, name, mesh) = self.model.as_ref().unwrap();
        out.model_name = name.clone();

        let presets = Presets::builtin();
        let mat = presets.material(&req.material).ok_or("unknown material")?;
        let pr = presets.printer(&req.printer).ok_or("unknown printer")?;
        let pm = PrintMat::from_id(&req.print_mat).unwrap_or(PrintMat::default_for(pr.tech));

        let an = analyze(
            mesh,
            &CheckSettings { min_feature: mat.min_feature_mm, min_draft_deg: mat.min_draft_deg, ..Default::default() },
        );
        if self.sent_key != Some(req.model_key) {
            out.model = Some(WireMesh::from(&an.mesh));
            self.sent_key = Some(req.model_key);
        }
        out.size = an.size.to_array();
        out.triangles = an.triangles;
        out.verdict = match an.verdict {
            Verdict::Good => 0,
            Verdict::Repaired => 1,
            Verdict::NeedsFlexible => 2,
            Verdict::NotMoldable => 3,
        };
        out.verdict_label = an.verdict.label().into();
        out.findings = wire_findings(&an.findings);
        out.best_axis = an.best_axis.dir.to_array();
        out.undercut_pct = an.best_axis.undercut_frac * 100.0;
        out.face_class = an
            .face_class
            .iter()
            .zip(an.thin_faces.iter().chain(std::iter::repeat(&false)))
            .map(|(c, thin)| {
                if *thin {
                    4
                } else {
                    match c {
                        FaceClass::Upper => 0,
                        FaceClass::Lower => 1,
                        FaceClass::LowDraft => 2,
                        FaceClass::Undercut => 3,
                    }
                }
            })
            .collect();
        out.ranking = rank_kinds(&an, mat, pr, pm)
            .into_iter()
            .map(|c| KindRow { kind: c.kind.id().into(), works: c.works, warnings: c.warnings, reason: c.reason })
            .collect();

        let Some(kind) = req.kind.as_deref().and_then(MoldKind::from_id) else { return Ok(()) };
        if an.verdict == Verdict::NotMoldable {
            out.mold_error = Some("This model can't be molded as it is (see the check above)".into());
            return Ok(());
        }
        let s = match &req.tune {
            Some(t) => MoldSettings { kind, ..t.clone() },
            None => MoldSettings::from_presets(kind, mat, pr, an.size),
        };
        match generate(be, &an.mesh, an.best_axis.dir, &s) {
            Ok(r) => {
                // parts stay in the mold frame (pull = up), ready to print
                let (cast_g, silicone_g) = r.amounts(mat);
                out.mold = Some(WireMold {
                    kind: kind.id().into(),
                    parts: r
                        .parts
                        .iter()
                        .map(|p| WirePart {
                            name: p.name.clone(),
                            role: match p.role {
                                PartRole::Mold => 0,
                                PartRole::Master => 1,
                                PartRole::Silicone => 2,
                                PartRole::Cast => 3,
                            },
                            color: p.color,
                            explode: p.explode.to_array(),
                            mesh: WireMesh::from(&p.mesh),
                        })
                        .collect(),
                    notes: r.notes.clone(),
                    warnings: r.warnings.clone(),
                    advice: wire_findings(&advise(&an, kind, mat, pr, pm)),
                    cast_g,
                    silicone_g,
                    settings: s.clone(),
                });
            }
            Err(e) => out.mold_error = Some(e.to_string()),
        }
        Ok(())
    }
}

pub fn encode<T: Serialize>(v: &T) -> Vec<u8> {
    postcard::to_allocvec(v).expect("encode")
}

pub fn decode<'a, T: Deserialize<'a>>(b: &'a [u8]) -> Result<T, String> {
    postcard::from_bytes(b).map_err(|e| e.to_string())
}
