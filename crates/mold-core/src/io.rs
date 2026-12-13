//! STL import/export.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use glam::Vec3;

use crate::{Mesh, MoldError, Result};

/// Load an ASCII or binary STL into an indexed mesh (duplicate vertices are merged by stl_io).
pub fn load_stl(path: impl AsRef<Path>) -> Result<Mesh> {
    let mut reader = BufReader::new(File::open(path)?);
    let indexed = stl_io::read_stl(&mut reader)?;
    let positions = indexed
        .vertices
        .iter()
        .map(|v| Vec3::new(v[0], v[1], v[2]))
        .collect();
    let triangles: Vec<[u32; 3]> = indexed
        .faces
        .iter()
        .map(|f| f.vertices.map(|i| i as u32))
        .collect();
    if triangles.is_empty() {
        return Err(MoldError::EmptyMesh);
    }
    Ok(Mesh { positions, triangles })
}

/// Write a mesh as binary STL.
pub fn save_stl(mesh: &Mesh, path: impl AsRef<Path>) -> Result<()> {
    let tris = mesh.triangles.iter().map(|t| {
        let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        stl_io::Triangle {
            normal: stl_io::Normal::new(n.to_array()),
            vertices: [a, b, c].map(|p| stl_io::Vertex::new(p.to_array())),
        }
    });
    let mut w = BufWriter::new(File::create(path)?);
    stl_io::write_stl(&mut w, tris)?;
    Ok(())
}
