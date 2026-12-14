//! Contoured parting surface: a height field z = h(x, y) that passes through
//! the model's outline (silhouette) and spreads out smoothly to the block walls.

use glam::{Vec2, Vec3};

use crate::bvh::Bvh;
use crate::{Aabb, Mesh};

pub struct HeightField {
    pub origin: Vec2,
    pub cell: f32,
    pub nx: usize,
    pub ny: usize,
    pub h: Vec<f32>,
}

impl HeightField {
    pub fn at(&self, p: Vec2) -> f32 {
        let q = (p - self.origin) / self.cell;
        let i = (q.x.floor() as isize).clamp(0, self.nx as isize - 2) as usize;
        let j = (q.y.floor() as isize).clamp(0, self.ny as isize - 2) as usize;
        let fx = (q.x - i as f32).clamp(0.0, 1.0);
        let fy = (q.y - j as f32).clamp(0.0, 1.0);
        let g = |i: usize, j: usize| self.h[j * self.nx + i];
        let a = g(i, j) * (1.0 - fx) + g(i + 1, j) * fx;
        let b = g(i, j + 1) * (1.0 - fx) + g(i + 1, j + 1) * fx;
        a * (1.0 - fy) + b * fy
    }

    /// Build the surface over `block`. `fallback` is the flat parting height.
    pub fn build(bvh: &Bvh, block: &Aabb, fallback: f32, margin: f32) -> HeightField {
        let lo = block.min.truncate() - Vec2::splat(1.0);
        let hi = block.max.truncate() + Vec2::splat(1.0);
        let ext = hi - lo;
        let cell = (ext.max_element() / 170.0).max(0.25);
        let nx = (ext.x / cell).ceil() as usize + 1;
        let ny = (ext.y / cell).ceil() as usize + 1;
        let mut h = vec![fallback; nx * ny];
        let mut known = vec![false; nx * ny];
        let z0 = block.min.z - 1.0;
        let zmin = block.min.z + margin;
        let zmax = block.max.z - margin;
        for j in 0..ny {
            for i in 0..nx {
                let p = Vec3::new(lo.x + i as f32 * cell, lo.y + j as f32 * cell, z0);
                let hits = bvh.ray_sorted(p, Vec3::Z, f32::MAX);
                if hits.len() >= 2 {
                    // middle of the topmost solid layer: for a cup that is
                    // the wall, not halfway between the floor and the rim
                    let a = z0 + hits[hits.len() - 2].t;
                    let b = z0 + hits[hits.len() - 1].t;
                    h[j * nx + i] = ((a + b) * 0.5).clamp(zmin, zmax);
                    known[j * nx + i] = true;
                }
            }
        }
        // Spread the outline heights outward: Gauss-Seidel on Laplace's equation.
        // Seed the unknown cells with the nearest-known average to converge faster.
        let iters = 4 * nx.max(ny);
        for _ in 0..iters {
            let mut delta = 0.0f32;
            for j in 0..ny {
                for i in 0..nx {
                    let k = j * nx + i;
                    if known[k] {
                        continue;
                    }
                    let mut s = 0.0;
                    let mut n = 0.0;
                    if i > 0 { s += h[k - 1]; n += 1.0; }
                    if i + 1 < nx { s += h[k + 1]; n += 1.0; }
                    if j > 0 { s += h[k - nx]; n += 1.0; }
                    if j + 1 < ny { s += h[k + nx]; n += 1.0; }
                    let v = s / n;
                    delta = delta.max((v - h[k]).abs());
                    h[k] = v;
                }
            }
            if delta < 1e-3 {
                break;
            }
        }
        for v in h.iter_mut() {
            *v = v.clamp(zmin, zmax);
        }
        HeightField { origin: lo, cell, nx, ny, h }
    }

    /// Closed solid: everything below the surface, down to `z_bottom`.
    pub fn slab(&self, z_bottom: f32) -> Mesh {
        let (nx, ny) = (self.nx, self.ny);
        let mut positions = Vec::with_capacity(nx * ny + 2 * (nx + ny) + 1);
        for j in 0..ny {
            for i in 0..nx {
                positions.push(Vec3::new(
                    self.origin.x + i as f32 * self.cell,
                    self.origin.y + j as f32 * self.cell,
                    self.h[j * nx + i],
                ));
            }
        }
        let top = |i: usize, j: usize| (j * nx + i) as u32;
        let mut triangles = Vec::with_capacity(2 * nx * ny + 6 * (nx + ny));
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let (a, b, c, d) = (top(i, j), top(i + 1, j), top(i + 1, j + 1), top(i, j + 1));
                triangles.push([a, b, c]);
                triangles.push([a, c, d]);
            }
        }
        // border loop, counter-clockwise seen from above
        let mut border: Vec<(usize, usize)> = Vec::new();
        border.extend((0..nx - 1).map(|i| (i, 0)));
        border.extend((0..ny - 1).map(|j| (nx - 1, j)));
        border.extend((1..nx).rev().map(|i| (i, ny - 1)));
        border.extend((1..ny).rev().map(|j| (0, j)));
        let base = positions.len() as u32;
        for &(i, j) in &border {
            let p = positions[top(i, j) as usize];
            positions.push(Vec3::new(p.x, p.y, z_bottom));
        }
        let center = positions.len() as u32;
        let c = (positions[0] + positions[top(nx - 1, ny - 1) as usize]) * 0.5;
        positions.push(Vec3::new(c.x, c.y, z_bottom));
        let nb = border.len();
        for k in 0..nb {
            let k1 = (k + 1) % nb;
            let (ta, tb) = (top(border[k].0, border[k].1), top(border[k1].0, border[k1].1));
            let (ba, bb) = (base + k as u32, base + k1 as u32);
            triangles.push([ba, bb, tb]);
            triangles.push([ba, tb, ta]);
            triangles.push([center, bb, ba]);
        }
        Mesh { positions, triangles }
    }
}
