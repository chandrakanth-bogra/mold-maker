//! Bounding volume hierarchy over triangles: ray casts, closest points and
//! overlap queries for the moldability check and parting surfaces.

use glam::Vec3;

use crate::{Aabb, Mesh};

#[derive(Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// leaf: first index into `order`; inner: left child (right = left + 1)
    start: u32,
    /// leaf: triangle count; inner: 0
    count: u32,
}

pub struct Bvh<'a> {
    pub mesh: &'a Mesh,
    nodes: Vec<Node>,
    order: Vec<u32>,
    tris: Vec<[Vec3; 3]>,
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub t: f32,
    pub tri: u32,
    /// true if the ray hit the front (outward) side of the triangle
    pub front: bool,
}

const LEAF: usize = 4;

impl<'a> Bvh<'a> {
    pub fn new(mesh: &'a Mesh) -> Self {
        let tris: Vec<[Vec3; 3]> = (0..mesh.triangles.len()).map(|t| mesh.tri(t)).collect();
        let centroids: Vec<Vec3> = tris.iter().map(|t| (t[0] + t[1] + t[2]) / 3.0).collect();
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let mut nodes = Vec::with_capacity(2 * tris.len() / LEAF + 2);
        nodes.push(Node { min: Vec3::ZERO, max: Vec3::ZERO, start: 0, count: 0 });
        let mut stack = vec![(0usize, 0usize, tris.len())];
        while let Some((ni, lo, hi)) = stack.pop() {
            let mut bmin = Vec3::splat(f32::MAX);
            let mut bmax = Vec3::splat(f32::MIN);
            let mut cmin = bmin;
            let mut cmax = bmax;
            for &t in &order[lo..hi] {
                for v in tris[t as usize] {
                    bmin = bmin.min(v);
                    bmax = bmax.max(v);
                }
                cmin = cmin.min(centroids[t as usize]);
                cmax = cmax.max(centroids[t as usize]);
            }
            let ext = cmax - cmin;
            if hi - lo <= LEAF || ext.max_element() <= 0.0 {
                nodes[ni] = Node { min: bmin, max: bmax, start: lo as u32, count: (hi - lo) as u32 };
                continue;
            }
            let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
            let mid = (lo + hi) / 2;
            order[lo..hi].select_nth_unstable_by(mid - lo, |a, b| {
                centroids[*a as usize][axis].total_cmp(&centroids[*b as usize][axis])
            });
            let left = nodes.len();
            nodes.push(Node { min: Vec3::ZERO, max: Vec3::ZERO, start: 0, count: 0 });
            nodes.push(Node { min: Vec3::ZERO, max: Vec3::ZERO, start: 0, count: 0 });
            nodes[ni] = Node { min: bmin, max: bmax, start: left as u32, count: 0 };
            stack.push((left, lo, mid));
            stack.push((left + 1, mid, hi));
        }
        Bvh { mesh, nodes, order, tris }
    }

    pub fn bounds(&self) -> Aabb {
        Aabb { min: self.nodes[0].min, max: self.nodes[0].max }
    }

    fn ray_box(n: &Node, o: Vec3, inv: Vec3, tmax: f32) -> bool {
        let t0 = (n.min - o) * inv;
        let t1 = (n.max - o) * inv;
        let tn = t0.min(t1).max_element();
        let tf = t0.max(t1).min_element();
        tf >= tn.max(0.0) && tn <= tmax
    }

    fn ray_tri(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> Option<(f32, bool)> {
        let e1 = t[1] - t[0];
        let e2 = t[2] - t[0];
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let s = o - t[0];
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = d.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let tt = e2.dot(q) * inv;
        (tt > 0.0).then_some((tt, det > 0.0))
    }

    /// Visit every triangle whose ray hit lies within `(0, tmax]`.
    pub fn ray_all(&self, o: Vec3, d: Vec3, tmax: f32, mut f: impl FnMut(Hit)) {
        if self.tris.is_empty() {
            return;
        }
        let inv = Vec3::ONE / d;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if !Self::ray_box(n, o, inv, tmax) {
                continue;
            }
            if n.count > 0 {
                for &t in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    if let Some((tt, front)) = Self::ray_tri(o, d, &self.tris[t as usize]) {
                        if tt <= tmax {
                            f(Hit { t: tt, tri: t, front });
                        }
                    }
                }
            } else {
                stack.push(n.start as usize);
                stack.push(n.start as usize + 1);
            }
        }
    }

    pub fn ray_first(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        self.ray_all(o, d, tmax, |h| {
            if best.is_none_or(|b| h.t < b.t) {
                best = Some(h);
            }
        });
        best
    }

    /// Ray hits sorted by distance.
    pub fn ray_sorted(&self, o: Vec3, d: Vec3, tmax: f32) -> Vec<Hit> {
        let mut v = Vec::new();
        self.ray_all(o, d, tmax, |h| v.push(h));
        v.sort_by(|a, b| a.t.total_cmp(&b.t));
        v
    }

    /// Is `p` inside the (closed) mesh? Majority vote of three ray parities.
    pub fn inside(&self, p: Vec3) -> bool {
        let dirs = [
            Vec3::new(0.0123, 0.0217, 1.0).normalize(),
            Vec3::new(1.0, 0.0331, -0.0129).normalize(),
            Vec3::new(-0.0213, 1.0, 0.0377).normalize(),
        ];
        let votes = dirs
            .iter()
            .filter(|d| {
                let mut n = 0;
                self.ray_all(p, **d, f32::MAX, |_| n += 1);
                n % 2 == 1
            })
            .count();
        votes >= 2
    }

    fn closest_on_tri(p: Vec3, t: &[Vec3; 3]) -> Vec3 {
        // Ericson, Real-Time Collision Detection 5.1.5
        let (a, b, c) = (t[0], t[1], t[2]);
        let ab = b - a;
        let ac = c - a;
        let ap = p - a;
        let d1 = ab.dot(ap);
        let d2 = ac.dot(ap);
        if d1 <= 0.0 && d2 <= 0.0 {
            return a;
        }
        let bp = p - b;
        let d3 = ab.dot(bp);
        let d4 = ac.dot(bp);
        if d3 >= 0.0 && d4 <= d3 {
            return b;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            return a + ab * (d1 / (d1 - d3));
        }
        let cp = p - c;
        let d5 = ab.dot(cp);
        let d6 = ac.dot(cp);
        if d6 >= 0.0 && d5 <= d6 {
            return c;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            return a + ac * (d2 / (d2 - d6));
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
            return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
        }
        let denom = 1.0 / (va + vb + vc);
        a + ab * (vb * denom) + ac * (vc * denom)
    }

    fn box_dist2(n: &Node, p: Vec3) -> f32 {
        let q = p.clamp(n.min, n.max);
        (q - p).length_squared()
    }

    /// Unsigned distance from `p` to the surface (search capped at `max_d`).
    pub fn distance(&self, p: Vec3, max_d: f32) -> f32 {
        let mut best = max_d * max_d;
        if self.tris.is_empty() {
            return max_d;
        }
        // fixed stack: this runs millions of times per offset, so no heap
        let mut stack = [0usize; 96];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = &self.nodes[ni];
            if Self::box_dist2(n, p) >= best {
                continue;
            }
            if n.count > 0 {
                for &t in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    let q = Self::closest_on_tri(p, &self.tris[t as usize]);
                    best = best.min((q - p).length_squared());
                }
            } else {
                let l = n.start as usize;
                let (dl, dr) = (Self::box_dist2(&self.nodes[l], p), Self::box_dist2(&self.nodes[l + 1], p));
                if sp + 2 > stack.len() {
                    // deeper than any tree we build; fall back to the plain walk
                    return self.distance_slow(p, max_d);
                }
                let (a, b) = if dl < dr { (l + 1, l) } else { (l, l + 1) };
                stack[sp] = a;
                stack[sp + 1] = b;
                sp += 2;
            }
        }
        best.sqrt()
    }

    fn distance_slow(&self, p: Vec3, max_d: f32) -> f32 {
        let mut best = max_d * max_d;
        if self.tris.is_empty() {
            return max_d;
        }
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if Self::box_dist2(n, p) >= best {
                continue;
            }
            if n.count > 0 {
                for &t in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    let q = Self::closest_on_tri(p, &self.tris[t as usize]);
                    best = best.min((q - p).length_squared());
                }
            } else {
                let l = n.start as usize;
                let (dl, dr) = (Self::box_dist2(&self.nodes[l], p), Self::box_dist2(&self.nodes[l + 1], p));
                if dl < dr {
                    stack.push(l + 1);
                    stack.push(l);
                } else {
                    stack.push(l);
                    stack.push(l + 1);
                }
            }
        }
        best.sqrt()
    }

    /// Triangles whose boxes overlap `b`.
    pub fn query_box(&self, b: &Aabb, mut f: impl FnMut(u32)) {
        if self.tris.is_empty() {
            return;
        }
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni];
            if n.max.cmplt(b.min).any() || n.min.cmpgt(b.max).any() {
                continue;
            }
            if n.count > 0 {
                for &t in &self.order[n.start as usize..(n.start + n.count) as usize] {
                    f(t);
                }
            } else {
                stack.push(n.start as usize);
                stack.push(n.start as usize + 1);
            }
        }
    }

    pub fn tri(&self, t: u32) -> &[Vec3; 3] {
        &self.tris[t as usize]
    }
}

/// Do two triangles properly cross each other? (Shared vertices should be
/// filtered by the caller.) Coplanar pairs are treated as not crossing.
pub fn tri_tri_cross(a: &[Vec3; 3], b: &[Vec3; 3]) -> bool {
    fn side(t: &[Vec3; 3], o: &[Vec3; 3]) -> Option<(Vec3, [f32; 3])> {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        let len = n.length();
        if len < 1e-12 {
            return None;
        }
        let n = n / len;
        let d = o.map(|p| n.dot(p - t[0]));
        Some((n, d))
    }
    let eps = 1e-6 * (a[0] - a[1]).length().max(1e-3);
    let Some((na, db)) = side(a, b) else { return false };
    if db.iter().all(|x| *x > eps) || db.iter().all(|x| *x < -eps) {
        return false;
    }
    let Some((nb, da)) = side(b, a) else { return false };
    if da.iter().all(|x| *x > eps) || da.iter().all(|x| *x < -eps) {
        return false;
    }
    if db.iter().all(|x| x.abs() <= eps) {
        return false; // coplanar
    }
    let dir = na.cross(nb);
    let axis = dir.abs().max_position();
    let interval = |t: &[Vec3; 3], d: [f32; 3]| -> Option<(f32, f32)> {
        let p = t.map(|v| v[axis]);
        let mut pts = Vec::with_capacity(2);
        for i in 0..3 {
            let j = (i + 1) % 3;
            if d[i].abs() <= eps {
                pts.push(p[i]);
            }
            if (d[i] > eps && d[j] < -eps) || (d[i] < -eps && d[j] > eps) {
                pts.push(p[i] + (p[j] - p[i]) * d[i] / (d[i] - d[j]));
            }
        }
        if pts.len() < 2 {
            return None;
        }
        let lo = pts.iter().copied().fold(f32::MAX, f32::min);
        let hi = pts.iter().copied().fold(f32::MIN, f32::max);
        Some((lo, hi))
    };
    let (Some((a0, a1)), Some((b0, b1))) = (interval(a, da), interval(b, db)) else {
        return false;
    };
    let overlap = a1.min(b1) - a0.max(b0);
    overlap > eps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn ray_and_inside_on_sphere() {
        let m = shapes::sphere(Vec3::ZERO, 10.0, 48);
        let b = Bvh::new(&m);
        let h = b.ray_first(Vec3::new(0.3, 0.2, -50.0), Vec3::Z, 1000.0).unwrap();
        assert!((h.t - 40.0).abs() < 0.2 && h.front);
        assert!(b.inside(Vec3::new(1.0, 2.0, 3.0)));
        assert!(!b.inside(Vec3::new(11.0, 0.0, 0.0)));
        assert!((b.distance(Vec3::new(20.0, 0.0, 0.0), 100.0) - 10.0).abs() < 0.1);
    }

    #[test]
    fn crossing_triangles() {
        let a = [Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let b = [Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 2.0, 0.5)];
        assert!(tri_tri_cross(&a, &b));
        let c = b.map(|p| p + Vec3::X * 5.0);
        assert!(!tri_tri_cross(&a, &c));
    }
}
