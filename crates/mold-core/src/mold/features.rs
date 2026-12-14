//! Shared mold features: parting height, sprue, vents, keys, bolts, offsets.

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::bvh::Bvh;
use crate::{shapes, Aabb, GeometryBackend, Mesh, Result};

pub const SEG: u32 = 40;

/// Flat parting height that traps the least surface: faces that look up must
/// sit above it, faces that look down below it.
pub fn best_parting_z(m: &Mesh) -> f32 {
    let b = m.aabb().unwrap();
    let n = 128;
    let mut ups: Vec<(f32, f32)> = Vec::new();
    let mut downs: Vec<(f32, f32)> = Vec::new();
    for t in 0..m.triangles.len() {
        let nz = m.face_normal(t).z;
        let [a, bb, c] = m.tri(t);
        let cz = (a.z + bb.z + c.z) / 3.0;
        let area = m.face_area(t);
        if nz > 0.05 {
            ups.push((cz, area * nz));
        } else if nz < -0.05 {
            downs.push((cz, area * -nz));
        }
    }
    let mut costs = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let z = b.min.z + b.size().z * (0.02 + 0.96 * i as f32 / n as f32);
        let c: f32 = ups.iter().filter(|(cz, _)| *cz < z).map(|(_, a)| a).sum::<f32>()
            + downs.iter().filter(|(cz, _)| *cz > z).map(|(_, a)| a).sum::<f32>();
        costs.push((z, c));
    }
    let min = costs.iter().map(|c| c.1).fold(f32::MAX, f32::min);
    let tol = min + 1e-3 * m.area().max(1e-6);
    // middle of the cheapest run
    let best: Vec<f32> = costs.iter().filter(|c| c.1 <= tol).map(|c| c.0).collect();
    let mut runs: Vec<Vec<f32>> = Vec::new();
    let step = b.size().z * 0.96 / n as f32 * 1.5;
    for z in best {
        match runs.last_mut() {
            Some(r) if z - r.last().unwrap() <= step => r.push(z),
            _ => runs.push(vec![z]),
        }
    }
    let run = runs.into_iter().max_by_key(|r| r.len()).unwrap();
    (run[0] + run[run.len() - 1]) * 0.5
}

/// Share of the surface that a flat cut at `z` locks in: faces that look up
/// below the cut, or down above it.
pub fn locked_frac(m: &Mesh, z: f32) -> f32 {
    let mut locked = 0.0;
    for t in 0..m.triangles.len() {
        let nz = m.face_normal(t).z;
        let [a, b, c] = m.tri(t);
        let cz = (a.z + b.z + c.z) / 3.0;
        if (nz > 0.05 && cz < z) || (nz < -0.05 && cz > z) {
            locked += m.face_area(t);
        }
    }
    locked / m.area().max(1e-9)
}

/// Highest point of the model, nudged toward the middle of a flat top.
pub fn top_point(m: &Mesh) -> Vec3 {
    let zmax = m.positions.iter().map(|p| p.z).fold(f32::MIN, f32::max);
    let tol = (m.aabb().unwrap().size().z * 0.01).max(0.05);
    let tops: Vec<Vec3> = m.positions.iter().copied().filter(|p| p.z >= zmax - tol).collect();
    let c = tops.iter().copied().sum::<Vec3>() / tops.len() as f32;
    let p = tops
        .iter()
        .copied()
        .min_by(|a, b| (a.truncate() - c.truncate()).length().total_cmp(&(b.truncate() - c.truncate()).length()))
        .unwrap();
    Vec3::new(p.x, p.y, zmax)
}

/// Pour channel from the model's top point up past `top_z`, with a funnel.
pub fn sprue(m: &Mesh, top_z: f32, r: f32, funnel_r: f32) -> Option<(Vec3, Vec<Mesh>)> {
    if r <= 0.0 {
        return None;
    }
    let p = top_point(m);
    let depth = (funnel_r - r).max(2.0) * 1.2;
    let mut v = vec![shapes::cylinder(p - Vec3::Z * r.min(1.5), Vec3::new(p.x, p.y, top_z + 2.0), r, SEG)];
    if top_z - depth > p.z + 0.5 {
        v.push(shapes::cone(
            Vec3::new(p.x, p.y, top_z - depth),
            Vec3::new(p.x, p.y, top_z + 2.0),
            r,
            funnel_r + 2.0 * (funnel_r - r) / depth,
            SEG,
        ));
    }
    Some((p, v))
}

/// Where the material goes in: the middle of the model's largest flat face on
/// the outside, or the top point when it has no real flat face.
#[derive(Debug, Clone, Copy)]
pub struct PourSite {
    pub point: Vec3,
    /// outward direction of the pour channel
    pub dir: Vec3,
    /// true when the site is a flat face (base of a figure, back of a coin)
    pub flat: bool,
}

pub fn pour_site(m: &Mesh, bvh: &Bvh, allow_down: bool) -> PourSite {
    let total = m.area().max(1e-9);
    let b = m.aabb().unwrap();
    let mut best: Option<(f32, PourSite)> = None;
    let dirs = [Vec3::Z, Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, -Vec3::Z];
    for d in dirs.into_iter().filter(|d| allow_down || d.z > -0.5) {
        let ext = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { b.min.x } else { b.max.x },
                    if i & 2 == 0 { b.min.y } else { b.max.y },
                    if i & 4 == 0 { b.min.z } else { b.max.z },
                )
                .dot(d)
            })
            .fold(f32::MIN, f32::max);
        let tol = (b.diagonal() * 0.02).max(0.1);
        let (mut area, mut c) = (0.0f32, Vec3::ZERO);
        for t in 0..m.triangles.len() {
            if m.face_normal(t).dot(d) < 0.985 {
                continue;
            }
            let [p0, p1, p2] = m.tri(t);
            let cen = (p0 + p1 + p2) / 3.0;
            if cen.dot(d) < ext - tol {
                continue;
            }
            let a = m.face_area(t);
            area += a;
            c += cen * a;
        }
        if area < total * 0.04 {
            continue;
        }
        let mut p = c / area;
        // the centroid of a ring is in its hole: snap onto the surface
        match bvh.ray_first(p + d * tol * 2.0, -d, tol * 4.0) {
            Some(h) => p = p + d * tol * 2.0 - d * h.t,
            None => continue,
        }
        let score = area * if d.z > 0.5 { 1.3 } else { 1.0 };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, PourSite { point: p, dir: d, flat: true }));
        }
    }
    best.map(|b| b.1).unwrap_or_else(|| PourSite { point: top_point(m), dir: Vec3::Z, flat: false })
}

/// Furthest extent of `b` along `d`.
pub fn extent(b: &Aabb, d: Vec3) -> f32 {
    (0..8)
        .map(|i| {
            Vec3::new(
                if i & 1 == 0 { b.min.x } else { b.max.x },
                if i & 2 == 0 { b.min.y } else { b.max.y },
                if i & 4 == 0 { b.min.z } else { b.max.z },
            )
            .dot(d)
        })
        .fold(f32::MIN, f32::max)
}

/// Sprue from the pour site out past `wall` (distance along the site's
/// direction), with a funnel at the outer end.
pub fn sprue_at(site: &PourSite, wall: f32, r: f32, funnel_r: f32) -> Vec<Mesh> {
    if r <= 0.0 {
        return vec![];
    }
    let d = site.dir;
    let p = site.point;
    let out = wall - p.dot(d);
    let depth = (funnel_r - r).max(2.0) * 1.2;
    let mut v = vec![shapes::cylinder(p - d * r.min(1.5), p + d * (out + 2.0), r, SEG)];
    if out - depth > 0.5 {
        v.push(shapes::cone(p + d * (out - depth), p + d * (out + 2.0), r, funnel_r + 2.0 * (funnel_r - r) / depth, SEG));
    }
    v
}

/// Vent points for a mold poured along `site.dir` (air collects at the
/// high points when the mold stands with the sprue up), and their channels
/// out to `wall`.
pub fn vents_along(m: &Mesh, site: &PourSite, n: usize, r: f32, wall: f32, min_gap: f32) -> (Vec<Vec3>, Vec<Mesh>) {
    if n == 0 || r <= 0.0 {
        return (vec![], vec![]);
    }
    let q = Quat::from_rotation_arc(site.dir, Vec3::Z);
    let rot = Mat4::from_quat(q);
    let mr = m.transformed(rot);
    let bvh = Bvh::new(&mr);
    // A high point as high as the pour hole, joined to it by a level ceiling,
    // lets its air out through the pour hole and needs no vent.
    let sp = q * site.point;
    let top = sp.z - 0.5;
    let joined = |p: Vec3| {
        let (a, b) = (p.truncate(), sp.truncate());
        let steps = ((a - b).length() / 0.5).ceil().max(1.0) as usize;
        // rounded edges near either end may dip outside: allow 10%
        [0.5f32, 1.5, 3.0].iter().any(|d| {
            let inside = (0..=steps)
                .filter(|i| bvh.inside(a.lerp(b, *i as f32 / steps as f32).extend(sp.z - d)))
                .count();
            inside as f32 >= 0.9 * (steps + 1) as f32
        })
    };
    let pts: Vec<Vec3> = vent_points(&mr, &bvh, n * 3, &[sp], min_gap)
        .into_iter()
        .filter(|p| p.z < top || !joined(*p))
        .take(n)
        .collect();
    let back = q.inverse();
    let pts: Vec<Vec3> = pts.into_iter().map(|p| back * p).collect();
    let cyl = pts
        .iter()
        .map(|p| shapes::cylinder(*p - site.dir * r.min(0.8), *p + site.dir * (wall - p.dot(site.dir) + 2.0), r, 16))
        .collect();
    (pts, cyl)
}

/// Local high points where air gets trapped, excluding near `avoid`.
pub fn vent_points(m: &Mesh, bvh: &Bvh, n: usize, avoid: &[Vec3], min_gap: f32) -> Vec<Vec3> {
    if n == 0 {
        return vec![];
    }
    let normals = m.vertex_normals();
    let b = m.aabb().unwrap();
    let r = (b.size().truncate().length() * 0.12).max(5.0);
    let cell = r;
    let key = |p: Vec3| ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32);
    let mut grid: std::collections::HashMap<(i32, i32), Vec<u32>> = Default::default();
    for (i, p) in m.positions.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    let mut peaks: Vec<Vec3> = Vec::new();
    for (i, p) in m.positions.iter().enumerate() {
        if normals[i].z < 0.3 {
            continue;
        }
        let (kx, ky) = key(*p);
        let mut is_max = true;
        'n: for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(ids) = grid.get(&(kx + dx, ky + dy)) {
                    for &j in ids {
                        let q = m.positions[j as usize];
                        if j as usize != i && (q.truncate() - p.truncate()).length() < r && q.z > p.z + 1e-4 {
                            is_max = false;
                            break 'n;
                        }
                    }
                }
            }
        }
        if is_max {
            peaks.push(*p);
        }
    }
    peaks.sort_by(|a, b| b.z.total_cmp(&a.z));
    let mut out: Vec<Vec3> = Vec::new();
    for p in peaks {
        if avoid.iter().chain(out.iter()).any(|q| (q.truncate() - p.truncate()).length() < min_gap.max(r * 0.8)) {
            continue;
        }
        // the vent must rise straight out without crossing the model
        if bvh.ray_first(p + Vec3::Z * 0.05, Vec3::Z, f32::MAX).is_some() {
            continue;
        }
        out.push(p);
        if out.len() >= n {
            break;
        }
    }
    out
}

pub fn vent_cylinders(points: &[Vec3], top_z: f32, r: f32) -> Vec<Mesh> {
    points
        .iter()
        .map(|p| shapes::cylinder(*p - Vec3::Z * r.min(0.8), Vec3::new(p.x, p.y, top_z + 2.0), r, 16))
        .collect()
}

/// Key centres on the parting plane near the block corners, kept clear of the model.
pub fn key_spots(block: &Aabb, z: f32, inset: f32, r: f32, bvh: &Bvh, gap: f32) -> Vec<Vec3> {
    let lo = block.min.truncate() + Vec2::splat(inset);
    let hi = block.max.truncate() - Vec2::splat(inset);
    let cands = [
        Vec2::new(lo.x, lo.y),
        Vec2::new(hi.x, hi.y),
        Vec2::new(hi.x, lo.y),
        Vec2::new(lo.x, hi.y),
        Vec2::new((lo.x + hi.x) * 0.5, lo.y),
        Vec2::new((lo.x + hi.x) * 0.5, hi.y),
        Vec2::new(lo.x, (lo.y + hi.y) * 0.5),
        Vec2::new(hi.x, (lo.y + hi.y) * 0.5),
    ];
    let mut out = Vec::new();
    for c in cands {
        let p = c.extend(z);
        if bvh.distance(p, r + gap + 1.0) > r + gap && !bvh.inside(p) {
            out.push(p);
        }
        if out.len() == 4 {
            break;
        }
    }
    out
}

/// Add bumps to `lower` and matching sockets to `upper`.
pub fn apply_keys(
    be: &dyn GeometryBackend,
    upper: &Mesh,
    lower: &Mesh,
    spots: &[Vec3],
    r: f32,
    clearance: f32,
) -> Result<(Mesh, Mesh)> {
    if spots.is_empty() {
        return Ok((upper.clone(), lower.clone()));
    }
    let bumps: Vec<Mesh> = spots.iter().map(|p| shapes::sphere(*p, r, 28)).collect();
    let sockets: Vec<Mesh> = spots.iter().map(|p| shapes::sphere(*p, r + clearance, 28)).collect();
    let mut l = vec![lower.clone()];
    l.extend(bumps);
    let lower = be.union_all(&l)?;
    let upper = be.subtract_all(upper, &sockets)?;
    Ok((upper, lower))
}

/// Small wedge-shaped notches on two sides of the parting line for a screwdriver.
pub fn pry_slots(block: &Aabb, z: f32) -> Vec<Mesh> {
    let c = block.center();
    let w = (block.size().y * 0.2).clamp(6.0, 16.0);
    [block.min.x, block.max.x]
        .iter()
        .map(|x| {
            Mesh::cuboid(Aabb {
                min: Vec3::new(x - 2.0, c.y - w * 0.5, z - 1.2),
                max: Vec3::new(x + 2.0, c.y + w * 0.5, z + 1.2),
            })
        })
        .collect()
}

/// The model grown outward by `d`, as a closed solid (true distance offset).
pub fn offset(be: &dyn GeometryBackend, m: &Mesh, bvh: &Bvh, d: f32) -> Result<Mesh> {
    Ok(offsets(be, m, bvh, &[d])?.remove(0))
}

/// The model grown outward by each distance in `ds`. The distance to the
/// model is sampled once on a grid and shared, because that sampling is most
/// of the cost (a glove mold needs two offsets).
pub fn offsets(be: &dyn GeometryBackend, m: &Mesh, bvh: &Bvh, ds: &[f32]) -> Result<Vec<Mesh>> {
    let b = m.aabb().unwrap();
    let dmin = ds.iter().cloned().fold(f32::MAX, f32::min);
    let dmax = ds.iter().cloned().fold(0.0, f32::max);
    let edge = (b.diagonal() / 80.0).clamp(0.8, 3.0).min(dmin * 0.5);
    let cap = dmax + edge * 3.0;
    let grid = DistGrid::sample(bvh, b.expanded(dmax + edge * 3.0), edge * 0.75, cap);
    let mut out = Vec::with_capacity(ds.len());
    for &d in ds {
        let bounds = b.expanded(d + edge * 2.0);
        let f = |p: Vec3| d - grid.at(p);
        let skin = be.level_set(&f, bounds, edge)?;
        // points deep inside the model read as far away (the distance is
        // capped and unsigned), so add the model back in
        out.push(be.union(&skin, m)?);
    }
    Ok(out)
}

/// Unsigned distance to a mesh, sampled on a regular grid, read back with
/// trilinear interpolation.
struct DistGrid {
    o: Vec3,
    h: f32,
    n: [usize; 3],
    v: Vec<f32>,
}

impl DistGrid {
    fn sample(bvh: &Bvh, b: Aabb, h: f32, cap: f32) -> Self {
        let size = b.size();
        let n = [0, 1, 2].map(|i| (size[i] / h).ceil() as usize + 2);
        let o = b.min;
        let mut v = Vec::with_capacity(n[0] * n[1] * n[2]);
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    v.push(bvh.distance(o + Vec3::new(i as f32, j as f32, k as f32) * h, cap));
                }
            }
        }
        DistGrid { o, h, n, v }
    }

    fn at(&self, p: Vec3) -> f32 {
        let q = (p - self.o) / self.h;
        let mut i = [0usize; 3];
        let mut t = [0f32; 3];
        for a in 0..3 {
            let x = q[a].clamp(0.0, (self.n[a] - 1) as f32 - 1e-3);
            i[a] = x.floor() as usize;
            t[a] = x - i[a] as f32;
        }
        let g = |x: usize, y: usize, z: usize| self.v[(z * self.n[1] + y) * self.n[0] + x];
        let (x, y, z) = (i[0], i[1], i[2]);
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let c00 = l(g(x, y, z), g(x + 1, y, z), t[0]);
        let c10 = l(g(x, y + 1, z), g(x + 1, y + 1, z), t[0]);
        let c01 = l(g(x, y, z + 1), g(x + 1, y, z + 1), t[0]);
        let c11 = l(g(x, y + 1, z + 1), g(x + 1, y + 1, z + 1), t[0]);
        l(l(c00, c10, t[1]), l(c01, c11, t[1]), t[2])
    }
}

/// Bolt holes through a flange: vertical cylinders at the given xy spots.
pub fn bolt_holes(spots: &[Vec2], z0: f32, z1: f32, d: f32) -> Vec<Mesh> {
    spots
        .iter()
        .map(|s| shapes::cylinder(s.extend(z0 - 1.0), s.extend(z1 + 1.0), d * 0.5, 20))
        .collect()
}
