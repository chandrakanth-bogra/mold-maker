//! `GeometryBackend` for the browser: the same manifold kernel, through its
//! official wasm build (manifold-3d), called from Rust via `web/geom.js`.

use glam::Vec3;
use mold_core::backend::{Field, GeometryBackend, Plane};
use mold_core::{Aabb, Mesh, MoldError, Result};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/web/geom.js")]
extern "C" {
    fn mf_last_error() -> String;
    fn mf_free(id: i32);
    fn mf_from_mesh(pos: &[f32], tri: &[u32]) -> i32;
    fn mf_empty() -> i32;
    fn mf_bool(op: u8, a: i32, b: i32) -> i32;
    fn mf_batch(op: u8, ids: &[i32]) -> i32;
    fn mf_split(id: i32, nx: f64, ny: f64, nz: f64, off: f64) -> Vec<i32>;
    fn mf_hull(pts: &[f32]) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn mf_level_set(grid: &[f32], nx: u32, ny: u32, nz: u32, ox: f64, oy: f64, oz: f64, h: f64, edge: f64) -> i32;
    fn mf_decompose(id: i32) -> Vec<i32>;
    fn mf_status(id: i32) -> String;
    fn mf_positions(id: i32) -> Vec<f32>;
    fn mf_tris() -> Vec<u32>;
}

/// A manifold owned by the JS table; freed on drop.
struct Mf(i32);

impl Drop for Mf {
    fn drop(&mut self) {
        if self.0 > 0 {
            mf_free(self.0);
        }
    }
}

fn wrap(id: i32, op: &str) -> Result<Mf> {
    if id <= 0 {
        return Err(MoldError::Geometry(format!("{op}: {}", mf_last_error())));
    }
    let m = Mf(id);
    let st = mf_status(id);
    if st != "NoError" && st != "0" {
        return Err(MoldError::Geometry(format!("{op}: {st}")));
    }
    Ok(m)
}

fn to_mf(m: &Mesh) -> Result<Mf> {
    if m.triangles.is_empty() {
        return wrap(mf_empty(), "empty");
    }
    let pos: Vec<f32> = m.positions.iter().flat_map(|p| p.to_array()).collect();
    let tri: Vec<u32> = m.triangles.iter().flatten().copied().collect();
    wrap(mf_from_mesh(&pos, &tri), "not a closed solid")
}

fn to_mesh(m: &Mf) -> Mesh {
    let pos = mf_positions(m.0);
    let tri = mf_tris();
    Mesh {
        positions: pos.chunks_exact(3).map(|c| Vec3::new(c[0], c[1], c[2])).collect(),
        triangles: tri.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct JsBackend;

impl JsBackend {
    fn boolean(&self, op: u8, a: &Mesh, b: &Mesh, name: &str) -> Result<Mesh> {
        let (a, b) = (to_mf(a)?, to_mf(b)?);
        Ok(to_mesh(&wrap(mf_bool(op, a.0, b.0), name)?))
    }
}

impl GeometryBackend for JsBackend {
    fn name(&self) -> &'static str {
        "manifold-3d (wasm)"
    }

    fn union(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        self.boolean(0, a, b, "union")
    }

    fn subtract(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        self.boolean(1, a, b, "subtract")
    }

    fn intersect(&self, a: &Mesh, b: &Mesh) -> Result<Mesh> {
        self.boolean(2, a, b, "intersect")
    }

    fn union_all(&self, parts: &[Mesh]) -> Result<Mesh> {
        if parts.is_empty() {
            return Ok(Mesh::default());
        }
        let ms = parts.iter().map(to_mf).collect::<Result<Vec<_>>>()?;
        let ids: Vec<i32> = ms.iter().map(|m| m.0).collect();
        Ok(to_mesh(&wrap(mf_batch(0, &ids), "union")?))
    }

    fn subtract_all(&self, a: &Mesh, cutters: &[Mesh]) -> Result<Mesh> {
        if cutters.is_empty() {
            return Ok(a.clone());
        }
        let mut ms = vec![to_mf(a)?];
        for c in cutters {
            ms.push(to_mf(c)?);
        }
        let ids: Vec<i32> = ms.iter().map(|m| m.0).collect();
        Ok(to_mesh(&wrap(mf_batch(1, &ids), "subtract")?))
    }

    fn split(&self, solid: &Mesh, plane: Plane) -> Result<(Mesh, Mesh)> {
        let s = to_mf(solid)?;
        let n = plane.normal;
        let ids = mf_split(s.0, n.x as f64, n.y as f64, n.z as f64, plane.offset as f64);
        let a = wrap(ids.first().copied().unwrap_or(-1), "split")?;
        let b = wrap(ids.get(1).copied().unwrap_or(-1), "split")?;
        Ok((to_mesh(&a), to_mesh(&b)))
    }

    fn hull(&self, points: &[Vec3]) -> Result<Mesh> {
        let pts: Vec<f32> = points.iter().flat_map(|p| p.to_array()).collect();
        Ok(to_mesh(&wrap(mf_hull(&pts), "hull")?))
    }

    fn level_set(&self, f: Field, b: Aabb, edge: f32) -> Result<Mesh> {
        // sample the field on a grid one cell wider than the bounds
        let size = b.max - b.min;
        let mut h = edge * 0.7;
        let count = |h: f32| ((size / h).ceil() + Vec3::splat(3.0)).max(Vec3::splat(4.0));
        while count(h).x * count(h).y * count(h).z > 8.0e6 {
            h *= 1.15;
        }
        let n = count(h);
        let (nx, ny, nz) = (n.x as u32, n.y as u32, n.z as u32);
        let o = b.min - Vec3::splat(h);
        let mut grid = Vec::with_capacity((nx * ny * nz) as usize);
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    grid.push(f(o + Vec3::new(i as f32, j as f32, k as f32) * h));
                }
            }
        }
        let id = mf_level_set(&grid, nx, ny, nz, o.x as f64, o.y as f64, o.z as f64, h as f64, edge as f64);
        Ok(to_mesh(&wrap(id, "level set")?))
    }

    fn components(&self, m: &Mesh) -> Result<Vec<Mesh>> {
        let s = to_mf(m)?;
        let ids = mf_decompose(s.0);
        let parts: Vec<Mf> = ids.into_iter().map(Mf).collect();
        Ok(parts.iter().map(to_mesh).collect())
    }

    fn validate(&self, m: &Mesh) -> Result<()> {
        to_mf(m).map(|_| ())
    }
}

/// Worker entry: run one encoded `JobRequest`, return an encoded `JobResult`.
#[wasm_bindgen]
pub fn run_job(req: &[u8]) -> Vec<u8> {
    use std::cell::RefCell;
    thread_local! {
        static RUNNER: RefCell<crate::job::Runner> = RefCell::new(crate::job::Runner::default());
    }
    let res = match crate::job::decode::<crate::job::JobRequest>(req) {
        Ok(r) => RUNNER.with(|run| run.borrow_mut().run(&JsBackend, r)),
        Err(e) => crate::job::JobResult { error: Some(format!("bad request: {e}")), ..Default::default() },
    };
    crate::job::encode(&res)
}
