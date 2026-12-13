//! Writes simple test models to `samples/`:
//! `cargo run -p mold-core --example make_samples`

use std::f32::consts::TAU;

use glam::Vec3;
use mold_core::{io, Aabb, Mesh};

fn torus(major: f32, minor: f32, seg_u: u32, seg_v: u32) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..seg_u {
        let u = i as f32 / seg_u as f32 * TAU;
        for j in 0..seg_v {
            let v = j as f32 / seg_v as f32 * TAU;
            let r = major + minor * v.cos();
            m.positions.push(Vec3::new(r * u.cos(), r * u.sin(), minor * v.sin()));
        }
    }
    let idx = |i: u32, j: u32| (i % seg_u) * seg_v + (j % seg_v);
    for i in 0..seg_u {
        for j in 0..seg_v {
            let (a, b, c, d) = (idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1));
            m.triangles.push([a, b, c]);
            m.triangles.push([a, c, d]);
        }
    }
    m
}

fn main() -> mold_core::Result<()> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    std::fs::create_dir_all(&dir)?;
    io::save_stl(&torus(30.0, 10.0, 96, 48), dir.join("torus.stl"))?;
    io::save_stl(
        &Mesh::cuboid(Aabb { min: Vec3::ZERO, max: Vec3::new(40.0, 25.0, 15.0) }),
        dir.join("block.stl"),
    )?;
    println!("wrote samples to {}", dir.display());
    Ok(())
}
