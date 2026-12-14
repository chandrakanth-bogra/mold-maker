//! Moldability check: is this mesh fit to mold, which way should the mold
//! open, and what will go wrong if we try.

use glam::Vec3;
use serde::Serialize;

use crate::bvh::{tri_tri_cross, Bvh};
use crate::repair::{self, RepairLog, Topology};
use crate::shapes::fibonacci_dirs;
use crate::{Aabb, Mesh};

#[derive(Debug, Clone, Copy)]
pub struct CheckSettings {
    /// smallest wall the cast material fills reliably (mm)
    pub min_feature: f32,
    /// draft the material needs to release from a rigid mold (degrees)
    pub min_draft_deg: f32,
    /// limit on triangles sampled for the pull-direction search
    pub max_samples: usize,
}

impl Default for CheckSettings {
    fn default() -> Self {
        Self { min_feature: 1.0, min_draft_deg: 1.0, max_samples: 12_000 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Verdict {
    /// A rigid two-part mold will release it.
    Good,
    /// Fine after automatic repair.
    Repaired,
    /// Undercuts: use silicone, a mother mold or more parts.
    NeedsFlexible,
    /// Cannot be molded as it is.
    NotMoldable,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Good => "Good for a rigid two-part mold",
            Verdict::Repaired => "Good after automatic repair",
            Verdict::NeedsFlexible => "Has undercuts: use silicone, a mother mold or more parts",
            Verdict::NotMoldable => "Not moldable as it is",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Severity {
    Info,
    Warn,
    Block,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub text: String,
}

/// How each triangle behaves for the chosen pull direction (for colouring).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FaceClass {
    /// released by the half that moves along +pull
    Upper,
    /// released by the half that moves along -pull
    Lower,
    /// steeper than the draft angle allows
    LowDraft,
    /// trapped both ways
    Undercut,
}

#[derive(Debug, Clone, Serialize)]
pub struct AxisScore {
    pub dir: Vec3,
    pub undercut_frac: f32,
    pub low_draft_frac: f32,
    pub depth: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
    pub triangles: usize,
    pub size: Vec3,
    pub volume_mm3: f32,
    pub area_mm2: f32,
    pub shells: usize,
    pub cavities: usize,
    pub self_intersections: usize,
    pub best_axis: AxisScore,
    /// best few axes, best first
    pub axes: Vec<AxisScore>,
    pub thin_frac: f32,
    pub min_thickness: f32,
    #[serde(skip)]
    pub face_class: Vec<FaceClass>,
    #[serde(skip)]
    pub thin_faces: Vec<bool>,
    #[serde(skip)]
    pub repair: RepairLog,
    #[serde(skip)]
    pub topology: Topology,
    /// the mesh after repair; molds are built from this
    #[serde(skip)]
    pub mesh: Mesh,
}

fn sample_tris(m: &Mesh, max: usize) -> Vec<u32> {
    let n = m.triangles.len();
    if n <= max {
        return (0..n as u32).collect();
    }
    let step = n as f32 / max as f32;
    (0..max).map(|i| (i as f32 * step) as u32).collect()
}

fn classify(bvh: &Bvh, m: &Mesh, t: usize, d: Vec3, sin_draft: f32, eps: f32) -> FaceClass {
    let n = m.face_normal(t);
    let [a, b, c] = m.tri(t);
    let p = (a + b + c) / 3.0 + n * eps;
    let free = |dir: Vec3| bvh.ray_first(p, dir, f32::MAX).is_none();
    let nd = n.dot(d);
    if nd > sin_draft {
        if free(d) { FaceClass::Upper } else if free(-d) && nd < 0.2 { FaceClass::LowDraft } else { FaceClass::Undercut }
    } else if nd < -sin_draft {
        if free(-d) { FaceClass::Lower } else if free(d) && nd > -0.2 { FaceClass::LowDraft } else { FaceClass::Undercut }
    } else if free(d) || free(-d) {
        FaceClass::LowDraft
    } else {
        FaceClass::Undercut
    }
}

fn score_axis(bvh: &Bvh, m: &Mesh, sample: &[u32], areas: &[f32], d: Vec3, s: &CheckSettings, eps: f32) -> AxisScore {
    let sin_draft = s.min_draft_deg.to_radians().sin();
    let (mut under, mut low, mut total) = (0.0, 0.0, 0.0);
    for &t in sample {
        let a = areas[t as usize];
        total += a;
        match classify(bvh, m, t as usize, d, sin_draft, eps) {
            FaceClass::Undercut => under += a,
            FaceClass::LowDraft => low += a,
            _ => {}
        }
    }
    let (lo, hi) = m
        .positions
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.dot(d)), hi.max(p.dot(d))));
    AxisScore { dir: d, undercut_frac: under / total.max(1e-9), low_draft_frac: low / total.max(1e-9), depth: hi - lo }
}

/// Candidate pull directions: the 13 axis-like ones plus a spread of others.
/// Only one of each opposite pair is needed.
fn candidate_axes() -> Vec<Vec3> {
    let mut v = vec![Vec3::Z, Vec3::Y, Vec3::X];
    for a in [-1.0f32, 1.0] {
        v.push(Vec3::new(1.0, a, 0.0).normalize());
        v.push(Vec3::new(1.0, 0.0, a).normalize());
        v.push(Vec3::new(0.0, 1.0, a).normalize());
    }
    for (a, b) in [(1.0f32, 1.0f32), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        v.push(Vec3::new(a, b, 1.0).normalize());
    }
    v.extend(fibonacci_dirs(96).into_iter().filter(|d| d.z > 0.05));
    v
}

fn is_axis_aligned(d: Vec3) -> bool {
    d.abs().max_element() > 0.999
}

pub fn analyze(input: &Mesh, s: &CheckSettings) -> Analysis {
    let mut findings = Vec::new();
    let mut add = |sev: Severity, text: String| findings.push(Finding { severity: sev, text });

    let before = repair::topology(input);
    let (mesh, log) = repair::repair(input);
    let topo = repair::topology(&mesh);
    let bounds = mesh.aabb().unwrap_or(Aabb { min: Vec3::ZERO, max: Vec3::ZERO });
    let size = bounds.size();
    let diag = size.length().max(1e-6);
    let eps = diag * 1e-5;

    for line in log.lines() {
        add(Severity::Info, format!("Fixed: {line}"));
    }
    if before.boundary_edges > 0 && topo.boundary_edges == 0 {
        add(Severity::Info, format!("Mesh had {} open edges; closed them", before.boundary_edges));
    }

    let mut blocked = false;
    if mesh.triangles.is_empty() {
        add(Severity::Block, "No triangles left after cleanup".into());
        blocked = true;
    }
    if topo.boundary_edges > 0 {
        add(Severity::Block, format!("Still open after repair ({} open edges): close the holes in a mesh editor", topo.boundary_edges));
        blocked = true;
    }
    if topo.nonmanifold_edges > 0 {
        add(Severity::Block, format!("{} edges are shared by more than two faces (non-manifold)", topo.nonmanifold_edges));
        blocked = true;
    }

    // units and size
    let max_dim = size.max_element();
    if max_dim < 2.0 {
        add(Severity::Warn, format!("Only {max_dim:.2} units across: was it saved in metres or inches? Scale it to mm"));
    } else if max_dim > 1500.0 {
        add(Severity::Warn, format!("{max_dim:.0} mm across: check the units"));
    }

    // shells and cavities
    let bvh = Bvh::new(&mesh);
    let mut shell_vol = vec![0.0f64; topo.components];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|i| mesh.positions[i as usize].as_dvec3());
        shell_vol[topo.component_of[t] as usize] += a.dot(b.cross(c)) / 6.0;
    }
    let cavities = shell_vol.iter().filter(|v| **v < 0.0).count();
    let shells = topo.components - cavities;
    if cavities > 0 {
        add(Severity::Block, format!("{cavities} sealed hollow space(s) inside: a cast fills from outside only. Make it solid, or add a core and a hole"));
        blocked = true;
    }
    if shells > 1 {
        add(Severity::Warn, format!("{shells} separate pieces: each needs its own pour path, or join them first"));
    }
    let volume = mesh.signed_volume();

    // self intersections (sampled when huge)
    let mut crossings = 0usize;
    let check: Vec<u32> = sample_tris(&mesh, 60_000);
    'outer: for &t in &check {
        let ta = mesh.triangles[t as usize];
        let tri = mesh.tri(t as usize);
        let bb = Aabb::from_points(tri).unwrap();
        let mut hit = false;
        bvh.query_box(&bb, |o| {
            if hit || o <= t {
                return;
            }
            let tb = mesh.triangles[o as usize];
            if ta.iter().any(|v| tb.contains(v)) {
                return;
            }
            if tri_tri_cross(&tri, bvh.tri(o)) {
                hit = true;
            }
        });
        if hit {
            crossings += 1;
            if crossings > 5000 {
                break 'outer;
            }
        }
    }
    if crossings > 0 {
        add(
            Severity::Warn,
            format!("{crossings} faces cut through other faces (self-intersecting). The mold engine merges them, but check the result"),
        );
    }

    // pull direction search: coarse pass, then refine the best few
    let areas: Vec<f32> = (0..mesh.triangles.len()).map(|t| mesh.face_area(t)).collect();
    let coarse = sample_tris(&mesh, (s.max_samples / 4).max(500));
    let fine = sample_tris(&mesh, s.max_samples);
    let mut axes: Vec<AxisScore> =
        candidate_axes().into_iter().map(|d| score_axis(&bvh, &mesh, &coarse, &areas, d, s, eps)).collect();
    axes.sort_by(|a, b| a.undercut_frac.total_cmp(&b.undercut_frac));
    axes.truncate(6);
    let mut axes: Vec<AxisScore> =
        axes.into_iter().map(|a| score_axis(&bvh, &mesh, &fine, &areas, a.dir, s, eps)).collect();
    // also always score the three main axes finely
    for d in [Vec3::Z, Vec3::Y, Vec3::X] {
        if !axes.iter().any(|a| a.dir.dot(d) > 0.999) {
            axes.push(score_axis(&bvh, &mesh, &fine, &areas, d, s, eps));
        }
    }
    let key = |a: &AxisScore| {
        // undercuts dominate; nudge toward main axes and shallow molds
        // (zero-draft walls are normal in printed molds, so they count for little)
        a.undercut_frac + 0.02 * a.low_draft_frac + if is_axis_aligned(a.dir) { 0.0 } else { 0.03 }
            + 0.01 * a.depth / diag
    };
    axes.sort_by(|a, b| key(a).total_cmp(&key(b)));
    let best = axes[0].clone();

    // classify every face for the best axis, plus thickness
    let sin_draft = s.min_draft_deg.to_radians().sin();
    let face_class: Vec<FaceClass> =
        (0..mesh.triangles.len()).map(|t| classify(&bvh, &mesh, t, best.dir, sin_draft, eps)).collect();
    let mut thin_faces = vec![false; mesh.triangles.len()];
    let (mut thin_area, mut total_area, mut min_thick) = (0.0, 0.0, f32::MAX);
    for t in 0..mesh.triangles.len() {
        let n = mesh.face_normal(t);
        let [a, b, c] = mesh.tri(t);
        let p = (a + b + c) / 3.0 - n * eps;
        total_area += areas[t];
        if let Some(h) = bvh.ray_first(p, -n, s.min_feature * 4.0) {
            min_thick = min_thick.min(h.t);
            if h.t < s.min_feature {
                thin_faces[t] = true;
                thin_area += areas[t];
            }
        }
    }
    let thin_frac = thin_area / total_area.max(1e-9);
    if thin_frac > 0.002 {
        add(
            Severity::Warn,
            format!(
                "{:.1}% of the surface is thinner than {:.1} mm (thinnest about {:.2} mm): may not fill or may break",
                thin_frac * 100.0,
                s.min_feature,
                min_thick
            ),
        );
    }

    let under = best.undercut_frac;
    if under > 0.005 {
        add(
            Severity::Warn,
            format!("{:.1}% of the surface is trapped for any two-part rigid mold (undercuts)", under * 100.0),
        );
    }
    if best.low_draft_frac > 0.05 {
        add(
            Severity::Info,
            format!(
                "{:.0}% of the surface has less than {:.1} degrees of draft: add release agent, or prefer silicone",
                best.low_draft_frac * 100.0,
                s.min_draft_deg
            ),
        );
    }

    let verdict = if blocked {
        Verdict::NotMoldable
    } else if under > 0.005 {
        Verdict::NeedsFlexible
    } else if log.changed() {
        Verdict::Repaired
    } else {
        Verdict::Good
    };

    Analysis {
        verdict,
        findings,
        triangles: mesh.triangles.len(),
        size,
        volume_mm3: volume,
        area_mm2: total_area,
        shells,
        cavities,
        self_intersections: crossings,
        best_axis: best,
        axes,
        thin_frac,
        min_thickness: if min_thick == f32::MAX { 0.0 } else { min_thick },
        face_class,
        thin_faces,
        repair: log,
        topology: topo,
        mesh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn sphere_is_good_and_hollow_sphere_is_not() {
        let s = shapes::sphere(Vec3::ZERO, 20.0, 48);
        let a = analyze(&s, &CheckSettings::default());
        assert_eq!(a.verdict, Verdict::Good, "{:?}", a.findings);

        let mut hollow = shapes::sphere(Vec3::ZERO, 20.0, 48);
        hollow.append(&shapes::sphere(Vec3::ZERO, 15.0, 48).flipped());
        let a = analyze(&hollow, &CheckSettings::default());
        assert_eq!(a.verdict, Verdict::NotMoldable, "{:?}", a.findings);
        assert_eq!(a.cavities, 1);
    }

    #[test]
    fn torus_opens_along_its_axis() {
        // standing torus: axis along Y, so the best pull is along Y
        let t = shapes::torus(Vec3::ZERO, 20.0, 6.0, 64, 24)
            .transformed(glam::Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2));
        let a = analyze(&t, &CheckSettings::default());
        assert!(a.best_axis.dir.y.abs() > 0.95, "{:?}", a.best_axis);
        assert!(a.best_axis.undercut_frac < 0.01);
    }
}
