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
        let cell = (ext.max_element() / 200.0).max(0.2);
        let nx = (ext.x / cell).ceil() as usize + 1;
        let ny = (ext.y / cell).ceil() as usize + 1;
        let n = nx * ny;
        let idx = |i: usize, j: usize| j * nx + i;
        let z0 = block.min.z - 1.0;
        let zmin = block.min.z + margin;
        let zmax = block.max.z - margin;

        // Topmost solid layer [a, b] of the model above each cell, if any.
        let mut layer: Vec<Option<(f32, f32)>> = vec![None; n];
        for j in 0..ny {
            for i in 0..nx {
                let p = Vec3::new(lo.x + i as f32 * cell, lo.y + j as f32 * cell, z0);
                let hits = bvh.ray_sorted(p, Vec3::Z, f32::MAX);
                if hits.len() >= 2 {
                    let a = z0 + hits[hits.len() - 2].t;
                    let b = z0 + hits[hits.len() - 1].t;
                    layer[idx(i, j)] = Some((a, b));
                }
            }
        }
        // Drop single cells where grazing rays flicker between hit and miss.
        let mut keep = layer.clone();
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let k = idx(i, j);
                let nb = [k - 1, k + 1, k - nx, k + nx];
                let c = nb.iter().filter(|&&q| layer[q].is_some()).count();
                if layer[k].is_some() && c == 0 {
                    keep[k] = None;
                }
            }
        }
        let layer = keep;

        // 1. The parting line: the outline of the model seen along the pull.
        //    A ray grazing the outline crosses a thin layer at the silhouette
        //    height, so the outline cells take the middle of their layer.
        let mut h = vec![fallback; n];
        let mut fixed = vec![false; n];
        let on_outline = |i: usize, j: usize| {
            let k = idx(i, j);
            layer[k].is_some()
                && (i == 0 || j == 0 || i + 1 == nx || j + 1 == ny || [k - 1, k + 1, k - nx, k + nx].iter().any(|&q| layer[q].is_none()))
        };
        for j in 0..ny {
            for i in 0..nx {
                if on_outline(i, j) {
                    let (a, b) = layer[idx(i, j)].unwrap();
                    h[idx(i, j)] = ((a + b) * 0.5).clamp(zmin, zmax);
                    fixed[idx(i, j)] = true;
                }
            }
        }
        // smooth the outline heights along the outline (median of outline neighbours)
        let hs = h.clone();
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let k = idx(i, j);
                if !fixed[k] {
                    continue;
                }
                let mut v: Vec<f32> = Vec::with_capacity(9);
                for dj in 0..3 {
                    for di in 0..3 {
                        let q = idx(i + di - 1, j + dj - 1);
                        if fixed[q] {
                            v.push(hs[q]);
                        }
                    }
                }
                v.sort_by(f32::total_cmp);
                h[k] = v[v.len() / 2];
            }
        }

        // 2. Spread the outline heights everywhere else (Laplace's equation,
        //    Gauss-Seidel), inside the outline as well as out to the walls.
        laplace(&mut h, &fixed, nx, ny);

        // 3. Inside the outline, keep the surface within the model's top layer,
        //    so it never cuts through the mold material: a cup's inside (open
        //    to the top) goes to the upper half, a bump's underside to the lower.
        for k in 0..n {
            if fixed[k] {
                continue;
            }
            if let Some((a, b)) = layer[k] {
                let e = ((b - a) * 0.25).min(0.3);
                h[k] = h[k].clamp(a + e, b - e);
            }
        }
        // 4. Where the surface drops into a pocket (a cup's rim to its floor),
        //    move the drop two cells into the wall, so the slope between grid
        //    points lies inside the model (the empty cavity) and the pocket's
        //    side stays clean.
        let cliff = (cell * 3.0).max(1.0);
        for _ in 0..2 {
            let prev = h.clone();
            for j in 1..ny - 1 {
                for i in 1..nx - 1 {
                    let k = idx(i, j);
                    let Some((a, b)) = layer[k] else { continue };
                    if fixed[k] {
                        continue;
                    }
                    let low = [k - 1, k + 1, k - nx, k + nx]
                        .iter()
                        .filter(|&&q| layer[q].is_some() && prev[q] < prev[k] - cliff)
                        .map(|&q| prev[q])
                        .fold(f32::MAX, f32::min);
                    let e = ((b - a) * 0.25).min(0.3);
                    if low < f32::MAX && low >= a + e && low <= b - e {
                        h[k] = low;
                    }
                }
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

/// Gauss-Seidel on Laplace's equation for the cells that are not `fixed`.
fn laplace(h: &mut [f32], fixed: &[bool], nx: usize, ny: usize) {
    let iters = 6 * nx.max(ny);
    for it in 0..iters {
        let mut delta = 0.0f32;
        // alternate the sweep direction so the values spread evenly
        let rev = it % 2 == 1;
        for jj in 0..ny {
            let j = if rev { ny - 1 - jj } else { jj };
            for ii in 0..nx {
                let i = if rev { nx - 1 - ii } else { ii };
                let k = j * nx + i;
                if fixed[k] {
                    continue;
                }
                let mut s = 0.0;
                let mut n = 0.0;
                if i > 0 { s += h[k - 1]; n += 1.0; }
                if i + 1 < nx { s += h[k + 1]; n += 1.0; }
                if j > 0 { s += h[k - nx]; n += 1.0; }
                if j + 1 < ny { s += h[k + nx]; n += 1.0; }
                let v = h[k] + 1.9 * (s / n - h[k]);
                delta = delta.max((v - h[k]).abs());
                h[k] = v;
            }
        }
        if delta < 1e-3 {
            break;
        }
    }
}
