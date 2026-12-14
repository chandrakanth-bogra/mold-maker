//! Closed, watertight primitive meshes (outward winding, shared vertices).
//!
//! Used for mold features (pins, sprues, vents) and for the generated test
//! models, so they must be valid manifold input on their own.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec2, Vec3};

use crate::{Aabb, Mesh};

/// Surface of revolution around +Z. `profile` is a list of `(radius, z)`.
///
/// Open profiles must start and end on the axis (radius 0) to be closed;
/// points with radius 0 collapse to a single pole vertex. A closed profile
/// (`closed = true`, e.g. a circle for a torus) wraps around. Traverse the
/// profile counter-clockwise in the (r, z) plane for outward normals.
pub fn revolve(profile: &[(f32, f32)], segments: u32, closed: bool) -> Mesh {
    let seg = segments.max(3) as usize;
    let mut positions = Vec::new();
    // ring[i][j] -> vertex index
    let mut ring: Vec<Vec<u32>> = Vec::with_capacity(profile.len());
    for &(r, z) in profile {
        if r <= 1e-6 {
            let id = positions.len() as u32;
            positions.push(Vec3::new(0.0, 0.0, z));
            ring.push(vec![id; seg]);
        } else {
            let mut ids = Vec::with_capacity(seg);
            for j in 0..seg {
                let a = TAU * j as f32 / seg as f32;
                ids.push(positions.len() as u32);
                positions.push(Vec3::new(r * a.cos(), r * a.sin(), z));
            }
            ring.push(ids);
        }
    }
    let n = profile.len();
    let rows = if closed { n } else { n - 1 };
    let mut triangles = Vec::new();
    for i in 0..rows {
        let i1 = (i + 1) % n;
        for j in 0..seg {
            let j1 = (j + 1) % seg;
            let a = ring[i][j];
            let b = ring[i][j1];
            let c = ring[i1][j1];
            let d = ring[i1][j];
            if a != b && a != c && b != c {
                triangles.push([a, b, c]);
            }
            if a != c && a != d && c != d {
                triangles.push([a, c, d]);
            }
        }
    }
    Mesh { positions, triangles }
}

/// UV sphere centred at `c`.
pub fn sphere(c: Vec3, r: f32, segments: u32) -> Mesh {
    let rings = (segments / 2).max(3);
    let profile: Vec<(f32, f32)> = (0..=rings)
        .map(|i| {
            let a = -PI / 2.0 + PI * i as f32 / rings as f32;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let mut m = revolve(&profile, segments, false);
    m.positions.iter_mut().for_each(|p| *p += c);
    m
}

fn orient(m: &mut Mesh, a: Vec3, b: Vec3) {
    let dir = (b - a).normalize_or_zero();
    let q = Quat::from_rotation_arc(Vec3::Z, if dir == Vec3::ZERO { Vec3::Z } else { dir });
    m.positions.iter_mut().for_each(|p| *p = q * *p + a);
}

/// Closed truncated cone from `a` (radius `ra`) to `b` (radius `rb`).
pub fn cone(a: Vec3, b: Vec3, ra: f32, rb: f32, segments: u32) -> Mesh {
    let h = (b - a).length();
    let mut profile = vec![(0.0, 0.0)];
    if ra > 1e-6 {
        profile.push((ra, 0.0));
    }
    if rb > 1e-6 {
        profile.push((rb, h));
    }
    profile.push((0.0, h));
    let mut m = revolve(&profile, segments, false);
    orient(&mut m, a, b);
    m
}

pub fn cylinder(a: Vec3, b: Vec3, r: f32, segments: u32) -> Mesh {
    cone(a, b, r, r, segments)
}

/// Cylinder with hemispherical ends (a "capsule"), from `a` to `b`.
pub fn capsule(a: Vec3, b: Vec3, r: f32, segments: u32) -> Mesh {
    let h = (b - a).length();
    let k = (segments / 4).max(2);
    let mut profile = Vec::new();
    for i in 0..=k {
        let t = -PI / 2.0 + (PI / 2.0) * i as f32 / k as f32;
        profile.push((r * t.cos(), r * t.sin()));
    }
    for i in 0..=k {
        let t = (PI / 2.0) * i as f32 / k as f32;
        profile.push((r * t.cos(), h + r * t.sin()));
    }
    let mut m = revolve(&profile, segments, false);
    orient(&mut m, a, b);
    m
}

/// Torus around +Z centred at `c`, lying flat.
pub fn torus(c: Vec3, major: f32, minor: f32, seg_major: u32, seg_minor: u32) -> Mesh {
    let profile: Vec<(f32, f32)> = (0..seg_minor)
        .map(|i| {
            let a = TAU * i as f32 / seg_minor as f32;
            (major + minor * a.cos(), minor * a.sin())
        })
        .collect();
    let mut m = revolve(&profile, seg_major, true);
    m.positions.iter_mut().for_each(|p| *p += c);
    m
}

pub fn cuboid(b: Aabb) -> Mesh {
    Mesh::cuboid(b)
}

/// Extrude a star-shaped polygon (every vertex visible from its centroid)
/// along +Z from `z0` to `z1`. The polygon must be counter-clockwise.
pub fn extrude_star(poly: &[Vec2], z0: f32, z1: f32) -> Mesh {
    let n = poly.len();
    let c = poly.iter().copied().sum::<Vec2>() / n as f32;
    let mut positions = Vec::with_capacity(2 * n + 2);
    for p in poly {
        positions.push(p.extend(z0));
    }
    for p in poly {
        positions.push(p.extend(z1));
    }
    let cb = positions.len() as u32;
    positions.push(c.extend(z0));
    positions.push(c.extend(z1));
    let ct = cb + 1;
    let mut triangles = Vec::new();
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (bi, bj, ti, tj) = (i, j, i + n as u32, j + n as u32);
        triangles.push([cb, bj, bi]); // bottom, facing -z
        triangles.push([ct, ti, tj]); // top, facing +z
        triangles.push([bi, bj, tj]); // side
        triangles.push([bi, tj, ti]);
    }
    Mesh { positions, triangles }
}

/// Regular star outline (counter-clockwise), `points` tips.
pub fn star_outline(c: Vec2, r_out: f32, r_in: f32, points: u32) -> Vec<Vec2> {
    (0..points * 2)
        .map(|i| {
            let a = PI / 2.0 + PI * i as f32 / points as f32;
            let r = if i % 2 == 0 { r_out } else { r_in };
            c + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Icosphere-ish set of unit directions (for hull offsets and sampling).
pub fn fibonacci_dirs(n: usize) -> Vec<Vec3> {
    let golden = PI * (3.0 - 5.0f32.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).sqrt();
            let t = golden * i as f32;
            Vec3::new(r * t.cos(), y, r * t.sin())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(m: &Mesh) -> bool {
        use std::collections::HashMap;
        let mut e: HashMap<(u32, u32), i32> = HashMap::new();
        for t in &m.triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *e.entry((a, b)).or_default() += 1;
                *e.entry((b, a)).or_default() -= 1;
            }
        }
        e.values().all(|v| *v == 0)
    }

    #[test]
    fn primitives_are_closed_and_outward() {
        for m in [
            sphere(Vec3::ZERO, 10.0, 32),
            cylinder(Vec3::ZERO, Vec3::new(3.0, 4.0, 10.0), 2.0, 24),
            cone(Vec3::ZERO, Vec3::Z * 5.0, 3.0, 1.0, 24),
            capsule(Vec3::ZERO, Vec3::X * 20.0, 3.0, 24),
            torus(Vec3::ZERO, 20.0, 5.0, 48, 24),
            extrude_star(&star_outline(Vec2::ZERO, 10.0, 4.0, 5), 0.0, 2.0),
        ] {
            assert!(closed(&m));
            assert!(m.signed_volume() > 0.0, "inside out");
        }
        let v = sphere(Vec3::ZERO, 10.0, 96).signed_volume();
        assert!((v - 4.0 / 3.0 * PI * 1000.0).abs() / v < 0.02);
    }
}
