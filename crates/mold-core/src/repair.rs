//! Mesh topology checks and safe automatic repair.

use std::collections::{HashMap, VecDeque};

use glam::Vec3;

use crate::bvh::Bvh;
use crate::Mesh;

/// Edge and component facts about a mesh.
#[derive(Debug, Clone, Default)]
pub struct Topology {
    /// edges used by exactly one triangle (holes)
    pub boundary_edges: usize,
    /// edges used by more than two triangles
    pub nonmanifold_edges: usize,
    /// edges whose two triangles wind the same way (flipped faces)
    pub misoriented_edges: usize,
    pub degenerate_tris: usize,
    /// triangle index -> component id
    pub component_of: Vec<u32>,
    pub components: usize,
}

fn edge_key(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

pub fn topology(m: &Mesh) -> Topology {
    let mut edges: HashMap<(u32, u32), Vec<(u32, bool)>> = HashMap::with_capacity(m.triangles.len() * 2);
    let mut degenerate = 0;
    for (ti, t) in m.triangles.iter().enumerate() {
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || m.face_cross(ti).length_squared() < 1e-14 {
            degenerate += 1;
        }
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a != b {
                edges.entry(edge_key(a, b)).or_default().push((ti as u32, a < b));
            }
        }
    }
    let mut topo = Topology { degenerate_tris: degenerate, ..Default::default() };
    let mut parent: Vec<u32> = (0..m.triangles.len() as u32).collect();
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    for uses in edges.values() {
        match uses.len() {
            1 => topo.boundary_edges += 1,
            2 => {
                if uses[0].1 == uses[1].1 {
                    topo.misoriented_edges += 1;
                }
            }
            _ => topo.nonmanifold_edges += 1,
        }
        for w in uses.windows(2) {
            let (a, b) = (find(&mut parent, w[0].0), find(&mut parent, w[1].0));
            if a != b {
                parent[a as usize] = b;
            }
        }
    }
    let mut ids: HashMap<u32, u32> = HashMap::new();
    topo.component_of = (0..m.triangles.len() as u32)
        .map(|t| {
            let r = find(&mut parent, t);
            let n = ids.len() as u32;
            *ids.entry(r).or_insert(n)
        })
        .collect();
    topo.components = ids.len();
    topo
}

impl Topology {
    pub fn is_closed_manifold(&self) -> bool {
        self.boundary_edges == 0 && self.nonmanifold_edges == 0 && self.misoriented_edges == 0
    }
}

/// What `repair` changed.
#[derive(Debug, Clone, Default)]
pub struct RepairLog {
    pub welded_vertices: usize,
    pub removed_degenerate: usize,
    pub removed_duplicate: usize,
    pub flipped_faces: usize,
    pub flipped_components: usize,
    pub filled_holes: usize,
    pub unfilled_holes: usize,
}

impl RepairLog {
    pub fn changed(&self) -> bool {
        self.welded_vertices + self.removed_degenerate + self.removed_duplicate + self.flipped_faces
            + self.flipped_components + self.filled_holes
            > 0
    }

    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        let mut add = |n: usize, s: &str| {
            if n > 0 {
                v.push(format!("{n} {s}"));
            }
        };
        add(self.welded_vertices, "duplicate vertices merged");
        add(self.removed_degenerate, "zero-area triangles removed");
        add(self.removed_duplicate, "duplicate triangles removed");
        add(self.flipped_faces, "flipped faces turned the right way");
        add(self.flipped_components, "inside-out parts turned outward");
        add(self.filled_holes, "holes closed");
        add(self.unfilled_holes, "holes too large to close safely");
        v
    }
}

/// Merge vertices closer than `tol`.
pub fn weld(m: &Mesh, tol: f32) -> (Mesh, usize) {
    let inv = 1.0 / tol.max(1e-9);
    let mut map: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(m.positions.len());
    let mut remap = Vec::with_capacity(m.positions.len());
    let mut positions = Vec::new();
    for p in &m.positions {
        let k = ((p.x * inv).round() as i64, (p.y * inv).round() as i64, (p.z * inv).round() as i64);
        let id = *map.entry(k).or_insert_with(|| {
            positions.push(*p);
            positions.len() as u32 - 1
        });
        remap.push(id);
    }
    let merged = m.positions.len() - positions.len();
    let triangles = m.triangles.iter().map(|t| t.map(|i| remap[i as usize])).collect();
    (Mesh { positions, triangles }, merged)
}

/// Make every component wind consistently, then point outward (or inward for
/// components nested inside another, i.e. internal cavities).
fn orient(m: &mut Mesh, log: &mut RepairLog) {
    let mut edges: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (ti, t) in m.triangles.iter().enumerate() {
        for k in 0..3 {
            edges.entry(edge_key(t[k], t[(k + 1) % 3])).or_default().push(ti as u32);
        }
    }
    let n = m.triangles.len();
    let mut seen = vec![false; n];
    let mut comps: Vec<Vec<u32>> = Vec::new();
    for start in 0..n {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut comp = vec![start as u32];
        let mut q = VecDeque::from([start as u32]);
        while let Some(t) = q.pop_front() {
            let tv = m.triangles[t as usize];
            for k in 0..3 {
                let (a, b) = (tv[k], tv[(k + 1) % 3]);
                let Some(nb) = edges.get(&edge_key(a, b)) else { continue };
                if nb.len() != 2 {
                    continue; // don't propagate across non-manifold edges
                }
                for &o in nb {
                    if o == t || seen[o as usize] {
                        continue;
                    }
                    let ov = m.triangles[o as usize];
                    // consistent neighbour must use the edge as b->a
                    let same_dir = (0..3).any(|j| ov[j] == a && ov[(j + 1) % 3] == b);
                    if same_dir {
                        m.triangles[o as usize] = [ov[0], ov[2], ov[1]];
                        log.flipped_faces += 1;
                    }
                    seen[o as usize] = true;
                    comp.push(o);
                    q.push_back(o);
                }
            }
        }
        comps.push(comp);
    }
    // outward test per component: nesting depth by sampling one point
    if comps.len() == 1 {
        let v = m.signed_volume();
        if v < 0.0 {
            m.triangles.iter_mut().for_each(|t| t.swap(1, 2));
            log.flipped_components += 1;
        }
        return;
    }
    let comp_meshes: Vec<Mesh> = comps
        .iter()
        .map(|c| Mesh { positions: m.positions.clone(), triangles: c.iter().map(|t| m.triangles[*t as usize]).collect() })
        .collect();
    let bvhs: Vec<Bvh> = comp_meshes.iter().map(Bvh::new).collect();
    for (ci, comp) in comps.iter().enumerate() {
        let t0 = comp[0] as usize;
        let [a, b, c] = m.tri(t0);
        let probe = (a + b + c) / 3.0;
        let depth = bvhs
            .iter()
            .enumerate()
            .filter(|(j, b)| *j != ci && b.inside(probe))
            .count();
        let want_positive = depth % 2 == 0;
        let v = comp_meshes[ci].signed_volume();
        if (v > 0.0) != want_positive {
            for &t in comp {
                m.triangles[t as usize].swap(1, 2);
            }
            log.flipped_components += 1;
        }
    }
}

/// Close boundary loops with a fan around their centroid. Loops longer than
/// `max_loop` edges are left open (too risky to guess the surface).
fn fill_holes(m: &mut Mesh, max_loop: usize, log: &mut RepairLog) {
    // directed boundary edges: an edge a->b whose reverse b->a is missing
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &m.triangles {
        for k in 0..3 {
            *directed.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    // hole edge goes b->a (reverse of the existing half-edge). A vertex can
    // have several (pinched holes), so keep a list per vertex and split the
    // walk into simple loops whenever it comes back to a vertex it passed.
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&(a, b), _) in directed.iter() {
        if !directed.contains_key(&(b, a)) {
            out.entry(b).or_default().push(a);
        }
    }
    let mut loops: Vec<Vec<u32>> = Vec::new();
    let mut open = 0usize;
    let starts: Vec<u32> = out.keys().copied().collect();
    for s0 in starts {
        while out.get(&s0).is_some_and(|v| !v.is_empty()) {
            let mut path = vec![s0];
            let mut cur = s0;
            loop {
                let Some(n) = out.get_mut(&cur).and_then(|v| v.pop()) else {
                    open += 1; // dead end: not a closed hole
                    break;
                };
                if let Some(pos) = path.iter().position(|&v| v == n) {
                    loops.push(path.split_off(pos));
                    if pos == 0 {
                        break;
                    }
                    path.push(n);
                    cur = n;
                    continue;
                }
                path.push(n);
                cur = n;
            }
        }
    }
    log.unfilled_holes += open;
    for lp in loops {
        if lp.len() < 3 || lp.len() > max_loop {
            log.unfilled_holes += 1;
            continue;
        }
        if lp.len() == 3 {
            m.triangles.push([lp[0], lp[1], lp[2]]);
        } else {
            let c = lp.iter().map(|i| m.positions[*i as usize]).sum::<Vec3>() / lp.len() as f32;
            let ci = m.positions.len() as u32;
            m.positions.push(c);
            for i in 0..lp.len() {
                m.triangles.push([lp[i], lp[(i + 1) % lp.len()], ci]);
            }
        }
        log.filled_holes += 1;
    }
}

/// Weld, clean, orient and close small holes. Returns the fixed mesh and a log.
pub fn repair(m: &Mesh) -> (Mesh, RepairLog) {
    let mut log = RepairLog::default();
    let diag = m.aabb().map(|b| b.diagonal()).unwrap_or(1.0);
    let (mut w, merged) = weld(m, (diag * 1e-6).max(1e-6));
    log.welded_vertices = merged;

    let before = w.triangles.len();
    let pos = w.positions.clone();
    w.triangles.retain(|t| {
        t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && {
            let [a, b, c] = t.map(|i| pos[i as usize]);
            (b - a).cross(c - a).length_squared() > 1e-16
        }
    });
    log.removed_degenerate = before - w.triangles.len();

    let before = w.triangles.len();
    let mut seen = std::collections::HashSet::new();
    w.triangles.retain(|t| {
        let mut k = *t;
        k.sort_unstable();
        seen.insert(k)
    });
    log.removed_duplicate = before - w.triangles.len();

    let topo = topology(&w);
    if topo.misoriented_edges > 0 || w.signed_volume() < 0.0 || topo.components > 1 {
        orient(&mut w, &mut log);
    }
    if topo.boundary_edges > 0 {
        fill_holes(&mut w, 400, &mut log);
        if log.filled_holes > 0 {
            let mut l2 = RepairLog::default();
            orient(&mut w, &mut l2);
            log.flipped_faces += l2.flipped_faces;
        }
    }
    // drop unreferenced vertices
    let mut used = vec![u32::MAX; w.positions.len()];
    let mut positions = Vec::new();
    for t in w.triangles.iter_mut() {
        for i in t.iter_mut() {
            if used[*i as usize] == u32::MAX {
                used[*i as usize] = positions.len() as u32;
                positions.push(w.positions[*i as usize]);
            }
            *i = used[*i as usize];
        }
    }
    w.positions = positions;
    (w, log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn repairs_flipped_holed_soup() {
        let good = shapes::sphere(Vec3::ZERO, 10.0, 32);
        // triangle soup: every triangle has its own vertices
        let mut soup = Mesh::default();
        for t in 0..good.triangles.len() {
            let base = soup.positions.len() as u32;
            soup.positions.extend(good.tri(t));
            soup.triangles.push([base, base + 1, base + 2]);
        }
        soup.triangles[5].swap(1, 2); // flipped face
        soup.triangles.remove(40); // a hole
        soup.triangles.iter_mut().for_each(|t| t.swap(1, 2)); // inside out
        let (fixed, log) = repair(&soup);
        let topo = topology(&fixed);
        assert!(topo.is_closed_manifold(), "{topo:?} {log:?}");
        assert!(fixed.signed_volume() > 0.0);
        assert!(log.welded_vertices > 0 && log.filled_holes == 1);
    }
}
