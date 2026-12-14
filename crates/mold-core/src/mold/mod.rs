//! Mold generators. Every generator works in the "mold frame": the pull
//! direction is +Z and the model is centred on the origin, so the parts come
//! out ready to print (parting face down).

pub mod features;
pub mod heightfield;
pub mod kinds;

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::presets::{Material, Printer, Tech, SILICONE_DENSITY};
use crate::{GeometryBackend, Mesh, MoldError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MoldKind {
    /// Two-part block, flat parting plane.
    Block,
    /// Two-part block, parting surface follows the model's outline.
    Contoured,
    /// Two-part thin shell that follows the model, with bolt flanges.
    Shell,
    /// Four-part block for models that lock in two directions.
    MultiPart,
    /// One-piece open-top mold (coins, tiles, soap, chocolate, press molds).
    OpenFace,
    /// Printed box and base for pouring a one-piece silicone mold over a printed master.
    PourBox,
    /// Printed rigid mother mold around a poured silicone layer.
    Mother,
}

impl MoldKind {
    pub const ALL: [MoldKind; 7] = [
        MoldKind::Block,
        MoldKind::Contoured,
        MoldKind::Shell,
        MoldKind::MultiPart,
        MoldKind::OpenFace,
        MoldKind::PourBox,
        MoldKind::Mother,
    ];

    pub fn id(self) -> &'static str {
        match self {
            MoldKind::Block => "block",
            MoldKind::Contoured => "contoured",
            MoldKind::Shell => "shell",
            MoldKind::MultiPart => "multipart",
            MoldKind::OpenFace => "openface",
            MoldKind::PourBox => "pourbox",
            MoldKind::Mother => "mother",
        }
    }

    pub fn from_id(s: &str) -> Option<MoldKind> {
        MoldKind::ALL.into_iter().find(|k| k.id() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            MoldKind::Block => "Two-part block (flat parting)",
            MoldKind::Contoured => "Two-part block (contoured parting)",
            MoldKind::Shell => "Two-part shell with flanges",
            MoldKind::MultiPart => "Four-part block",
            MoldKind::OpenFace => "Open-face one-piece",
            MoldKind::PourBox => "Silicone pour box",
            MoldKind::Mother => "Silicone glove + mother mold",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartRole {
    /// Printed mold piece
    Mold,
    /// Printed copy of the model used as a master (with stem)
    Master,
    /// Silicone you pour: shown, not printed
    Silicone,
    /// The cast itself, for preview
    Cast,
}

#[derive(Debug, Clone)]
pub struct MoldPart {
    pub name: String,
    pub role: PartRole,
    pub mesh: Mesh,
    pub color: [f32; 3],
    /// Direction to move this part in an exploded view.
    pub explode: Vec3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldSettings {
    pub kind: MoldKind,
    /// Wall around the cavity (block molds) in mm.
    pub wall: f32,
    /// Shell thickness for shell and mother molds.
    pub shell: f32,
    /// Silicone thickness for pour box and mother molds.
    pub silicone: f32,
    /// Fit clearance between printed parts.
    pub clearance: f32,
    pub key_radius: f32,
    pub sprue_radius: f32,
    pub funnel_radius: f32,
    pub vent_radius: f32,
    pub max_vents: usize,
    /// Scale the cavity up by this much (cast shrink), percent.
    pub shrink_pct: f32,
    /// Pull direction in model space; `None` = use the analysis result / +Z.
    pub pull: Option<Vec3>,
    /// Flange width for shell and mother molds.
    pub flange: f32,
    /// Bolt hole diameter for flanges (M3 = 3.4).
    pub bolt_d: f32,
}

impl Default for MoldSettings {
    fn default() -> Self {
        Self {
            kind: MoldKind::Block,
            wall: 10.0,
            shell: 3.0,
            silicone: 6.0,
            clearance: 0.3,
            key_radius: 3.5,
            sprue_radius: 4.0,
            funnel_radius: 9.0,
            vent_radius: 1.0,
            max_vents: 4,
            shrink_pct: 0.0,
            pull: None,
            flange: 10.0,
            bolt_d: 3.4,
        }
    }
}

impl MoldSettings {
    /// Settings from a material and printer, sized to the model.
    pub fn from_presets(kind: MoldKind, mat: &Material, printer: &Printer, model_size: Vec3) -> MoldSettings {
        let max_dim = model_size.max_element();
        let min_dim = model_size.min_element();
        let wall = (max_dim * 0.15).clamp(mat.min_wall_mm.max(printer.min_wall_mm * 3.0).max(6.0), 25.0);
        let sprue_r = if mat.sprue_d_mm > 0.0 { (mat.sprue_d_mm * 0.5).min(min_dim.max(4.0) * 0.6) } else { 0.0 };
        MoldSettings {
            kind,
            wall,
            shell: (printer.min_wall_mm * 2.0).max(mat.min_wall_mm).max(2.4),
            silicone: mat.silicone_mm,
            clearance: printer.clearance_mm,
            key_radius: (wall * 0.3).clamp(2.0, 5.0),
            sprue_radius: sprue_r,
            funnel_radius: (sprue_r * 2.2).max(sprue_r + 3.0),
            vent_radius: (mat.vent_d_mm * 0.5).max(if printer.tech == Tech::Fdm { 0.8 } else { 0.5 }),
            max_vents: if mat.vent_d_mm > 0.0 { 4 } else { 0 },
            shrink_pct: mat.shrink_pct.max(0.0),
            pull: None,
            flange: (wall * 1.2).clamp(8.0, 18.0),
            bolt_d: 3.4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MoldResult {
    pub kind: MoldKind,
    pub parts: Vec<MoldPart>,
    /// model space -> mold frame
    pub frame: Mat4,
    /// parting height (mold frame), where it applies
    pub parting_z: Option<f32>,
    pub cavity_volume_mm3: f32,
    pub silicone_volume_mm3: f32,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
}

impl MoldResult {
    pub fn printed_parts(&self) -> impl Iterator<Item = &MoldPart> {
        self.parts.iter().filter(|p| matches!(p.role, PartRole::Mold | PartRole::Master))
    }

    /// Grams of cast material and silicone, with 10% for spills and the sprue.
    pub fn amounts(&self, mat: &Material) -> (f32, f32) {
        let cast = self.cavity_volume_mm3 / 1000.0 * mat.density * 1.1;
        let sil = self.silicone_volume_mm3 / 1000.0 * SILICONE_DENSITY * 1.1;
        (cast, sil)
    }
}

/// Rotate `pull` onto +Z, scale for shrink and centre the model on the origin.
pub fn mold_frame(model: &Mesh, pull: Vec3, shrink_pct: f32) -> Result<(Mat4, Mesh)> {
    if model.is_empty() {
        return Err(MoldError::EmptyMesh);
    }
    let q = Quat::from_rotation_arc(pull.normalize_or_zero(), Vec3::Z);
    let s = 1.0 + shrink_pct.max(0.0) / 100.0;
    let rot = Mat4::from_scale_rotation_translation(Vec3::splat(s), q, Vec3::ZERO);
    let rotated = model.transformed(rot);
    let c = rotated.aabb().unwrap().center();
    let frame = Mat4::from_translation(-c) * rot;
    Ok((frame, model.transformed(frame)))
}

/// Build the mold. `model` should already be repaired (see `analysis`).
pub fn generate(backend: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    let pull = s.pull.unwrap_or(pull);
    let mut r = build(backend, model, pull, s)?;
    if s.kind == MoldKind::Contoured && clean_parts(backend, &mut r)? {
        // the shaped cut left loose pieces: a flat cut is the safer mold
        let mut flat = build(backend, model, pull, &MoldSettings { kind: MoldKind::Block, ..s.clone() })?;
        clean_parts(backend, &mut flat)?;
        flat.kind = MoldKind::Contoured;
        flat.warnings.insert(0, "The shaped parting cut left loose pieces on this model, so this is a flat cut instead".into());
        return Ok(flat);
    }
    clean_parts(backend, &mut r)?;
    Ok(r)
}

/// Drop slivers left by the cuts (under 1% of a part) and warn about any
/// real loose piece. Returns true if a part has a loose piece.
fn clean_parts(be: &dyn GeometryBackend, r: &mut MoldResult) -> Result<bool> {
    let mut loose = false;
    let mut dropped = 0;
    for p in r.parts.iter_mut().filter(|p| p.role != PartRole::Cast) {
        let comps = be.components(&p.mesh)?;
        if comps.len() <= 1 {
            continue;
        }
        let big = comps.iter().map(|c| c.signed_volume()).fold(0.0, f32::max);
        let (keep, drop): (Vec<Mesh>, Vec<Mesh>) = comps.into_iter().partition(|c| c.signed_volume() >= big * 0.01);
        dropped += drop.len();
        if keep.len() > 1 {
            loose = true;
            r.warnings.push(format!(
                "{} comes out as {} separate pieces: a loose core is trapped by the model",
                p.name,
                keep.len()
            ));
        }
        p.mesh = Mesh::concat(keep.iter());
    }
    if dropped > 0 {
        r.notes.push(format!("Removed {dropped} tiny loose slivers left by the cuts"));
    }
    Ok(loose)
}

fn build(backend: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    match s.kind {
        MoldKind::Block => kinds::block(backend, model, pull, s, false),
        MoldKind::Contoured => kinds::block(backend, model, pull, s, true),
        MoldKind::MultiPart => kinds::multipart(backend, model, pull, s),
        MoldKind::Shell => kinds::shell(backend, model, pull, s),
        MoldKind::OpenFace => kinds::open_face(backend, model, s),
        MoldKind::PourBox => kinds::pour_box(backend, model, pull, s),
        MoldKind::Mother => kinds::mother(backend, model, pull, s),
    }
}

pub const COLOR_A: [f32; 3] = [0.30, 0.56, 0.86];
pub const COLOR_B: [f32; 3] = [0.93, 0.55, 0.24];
pub const COLOR_C: [f32; 3] = [0.40, 0.72, 0.45];
pub const COLOR_D: [f32; 3] = [0.70, 0.45, 0.80];
pub const COLOR_CAST: [f32; 3] = [0.85, 0.72, 0.35];
pub const COLOR_SILICONE: [f32; 3] = [0.92, 0.40, 0.55];
pub const COLOR_MASTER: [f32; 3] = [0.75, 0.75, 0.78];
