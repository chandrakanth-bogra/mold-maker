use glam::{Mat4, Vec3};

/// Axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn from_points(pts: impl IntoIterator<Item = Vec3>) -> Option<Aabb> {
        let mut it = pts.into_iter();
        let first = it.next()?;
        let (min, max) = it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Some(Aabb { min, max })
    }

    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }

    pub fn diagonal(&self) -> f32 {
        self.size().length()
    }

    pub fn contains(&self, p: Vec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }

    /// Grow the box by `margin` on every side.
    pub fn expanded(&self, margin: f32) -> Aabb {
        Aabb {
            min: self.min - Vec3::splat(margin),
            max: self.max + Vec3::splat(margin),
        }
    }
}

/// Indexed triangle mesh. Units are whatever the STL used (usually mm).
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn aabb(&self) -> Option<Aabb> {
        let first = *self.positions.first()?;
        let (min, max) = self
            .positions
            .iter()
            .fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        Some(Aabb { min, max })
    }

    /// Smooth per-vertex normals (area weighted).
    pub fn vertex_normals(&self) -> Vec<Vec3> {
        let mut n = vec![Vec3::ZERO; self.positions.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.positions[i as usize]);
            let face = (b - a).cross(c - a);
            for &i in t {
                n[i as usize] += face;
            }
        }
        n.into_iter().map(|v| v.normalize_or_zero()).collect()
    }

    /// Axis-aligned box mesh (12 triangles, outward winding).
    pub fn cuboid(b: Aabb) -> Mesh {
        let (lo, hi) = (b.min, b.max);
        let positions = vec![
            Vec3::new(lo.x, lo.y, lo.z),
            Vec3::new(hi.x, lo.y, lo.z),
            Vec3::new(hi.x, hi.y, lo.z),
            Vec3::new(lo.x, hi.y, lo.z),
            Vec3::new(lo.x, lo.y, hi.z),
            Vec3::new(hi.x, lo.y, hi.z),
            Vec3::new(hi.x, hi.y, hi.z),
            Vec3::new(lo.x, hi.y, hi.z),
        ];
        let triangles = vec![
            [0, 2, 1], [0, 3, 2], // bottom (-z)
            [4, 5, 6], [4, 6, 7], // top (+z)
            [0, 1, 5], [0, 5, 4], // front (-y)
            [3, 7, 6], [3, 6, 2], // back (+y)
            [0, 4, 7], [0, 7, 3], // left (-x)
            [1, 2, 6], [1, 6, 5], // right (+x)
        ];
        Mesh { positions, triangles }
    }

    pub fn tri(&self, t: usize) -> [Vec3; 3] {
        self.triangles[t].map(|i| self.positions[i as usize])
    }

    /// Unnormalised face normal (length = 2 * area).
    pub fn face_cross(&self, t: usize) -> Vec3 {
        let [a, b, c] = self.tri(t);
        (b - a).cross(c - a)
    }

    pub fn face_normal(&self, t: usize) -> Vec3 {
        self.face_cross(t).normalize_or_zero()
    }

    pub fn face_area(&self, t: usize) -> f32 {
        self.face_cross(t).length() * 0.5
    }

    pub fn area(&self) -> f32 {
        (0..self.triangles.len()).map(|t| self.face_area(t)).sum()
    }

    /// Signed volume (positive for outward-facing closed meshes).
    pub fn signed_volume(&self) -> f32 {
        let mut v = 0.0f64;
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.positions[i as usize].as_dvec3());
            v += a.dot(b.cross(c));
        }
        (v / 6.0) as f32
    }

    pub fn transformed(&self, m: Mat4) -> Mesh {
        let flip = m.determinant() < 0.0;
        Mesh {
            positions: self.positions.iter().map(|p| m.transform_point3(*p)).collect(),
            triangles: if flip {
                self.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect()
            } else {
                self.triangles.clone()
            },
        }
    }

    pub fn translated(&self, d: Vec3) -> Mesh {
        Mesh {
            positions: self.positions.iter().map(|p| *p + d).collect(),
            triangles: self.triangles.clone(),
        }
    }

    pub fn flipped(&self) -> Mesh {
        Mesh {
            positions: self.positions.clone(),
            triangles: self.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect(),
        }
    }

    /// Merge several meshes into one (no boolean).
    pub fn concat<'a>(parts: impl IntoIterator<Item = &'a Mesh>) -> Mesh {
        let mut m = Mesh::default();
        for p in parts {
            m.append(p);
        }
        m
    }

    /// Append another mesh (no boolean, just concatenation).
    pub fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.triangles
            .extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuboid_bounds_round_trip() {
        let b = Aabb { min: Vec3::ZERO, max: Vec3::new(1.0, 2.0, 3.0) };
        let m = Mesh::cuboid(b);
        assert_eq!(m.triangles.len(), 12);
        assert_eq!(m.aabb(), Some(b));
    }
}
