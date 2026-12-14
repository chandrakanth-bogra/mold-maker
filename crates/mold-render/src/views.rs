//! Scenes for the standard views: moldability heatmap, exploded mold, and
//! the "open book" view that lays the halves cavity-up side by side.

use glam::{Mat4, Quat, Vec3};
use mold_core::analysis::{Analysis, FaceClass};
use mold_core::mold::{MoldResult, PartRole};

use crate::Scene;

pub const C_UPPER: [f32; 3] = [0.35, 0.75, 0.40];
pub const C_LOWER: [f32; 3] = [0.32, 0.55, 0.90];
pub const C_LOWDRAFT: [f32; 3] = [0.98, 0.65, 0.20];
pub const C_UNDERCUT: [f32; 3] = [0.92, 0.22, 0.20];
pub const C_THIN: [f32; 3] = [0.70, 0.30, 0.85];

/// Model coloured by how each face releases along the best pull (pull = up).
pub fn analysis_scene(a: &Analysis) -> Scene {
    let q = Quat::from_rotation_arc(a.best_axis.dir.normalize_or_zero(), Vec3::Z);
    let xf = Mat4::from_quat(q);
    let mut s = Scene::new();
    s.add_with(&a.mesh, xf, |t| {
        if a.thin_faces.get(t).copied().unwrap_or(false) {
            return C_THIN;
        }
        match a.face_class.get(t) {
            Some(FaceClass::Upper) => C_UPPER,
            Some(FaceClass::Lower) => C_LOWER,
            Some(FaceClass::LowDraft) => C_LOWDRAFT,
            Some(FaceClass::Undercut) => C_UNDERCUT,
            None => [0.7, 0.7, 0.7],
        }
    });
    s
}

fn extent_along(r: &MoldResult, d: Vec3) -> f32 {
    let Some(b) = r.parts.iter().filter_map(|p| p.mesh.aabb()).reduce(|a, b| a.union(&b)) else { return 1.0 };
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { b.min.x } else { b.max.x },
            if i & 2 == 0 { b.min.y } else { b.max.y },
            if i & 4 == 0 { b.min.z } else { b.max.z },
        );
        lo = lo.min(c.dot(d));
        hi = hi.max(c.dot(d));
    }
    (hi - lo).max(1.0)
}

/// Parts pushed apart along their explode directions; the cast sits in the middle.
pub fn exploded_scene(r: &MoldResult, show_cast: bool) -> Scene {
    let mut s = Scene::new();
    for p in &r.parts {
        if p.role == PartRole::Cast && !show_cast {
            continue;
        }
        let d = p.explode;
        let off = if d.length_squared() > 0.0 { d.normalize() * (extent_along(r, d.normalize()) * 0.45 + 6.0) } else { Vec3::ZERO };
        s.add(&p.mesh, Mat4::from_translation(off), p.color);
    }
    s
}

/// Mold halves laid cavity-up side by side (parts that rise along +Z are
/// flipped over), so the inside of the cut can be seen from above.
pub fn open_scene(r: &MoldResult) -> Scene {
    let molds: Vec<_> = r.parts.iter().filter(|p| p.role == PartRole::Mold).collect();
    let mut s = Scene::new();
    let mut x = 0.0f32;
    for p in molds {
        let Some(b) = p.mesh.aabb() else { continue };
        let flip = p.explode.z > 0.3;
        let rot = if flip { Mat4::from_rotation_y(std::f32::consts::PI) } else { Mat4::IDENTITY };
        let m = p.mesh.transformed(rot);
        let mb = m.aabb().unwrap();
        let gap = b.size().x.max(b.size().y) * 0.12 + 4.0;
        let xf = Mat4::from_translation(Vec3::new(x - mb.min.x, -mb.center().y, -mb.min.z));
        x += mb.size().x + gap;
        s.add(&m, xf, p.color);
    }
    s
}
