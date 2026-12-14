//! Test models of rising complexity, all generated here (no licences to
//! track). Each is a closed solid in mm, standing on z = 0.

use glam::{Mat4, Vec2, Vec3};

use crate::{shapes, Aabb, GeometryBackend, Mesh, Result};

pub struct Sample {
    pub id: &'static str,
    pub name: &'static str,
    /// What the sample is meant to test.
    pub tests: &'static str,
}

pub const SAMPLES: [Sample; 10] = [
    Sample { id: "cube", name: "Cube", tests: "Simplest case: flat faces, no undercuts" },
    Sample { id: "puck", name: "Puck", tests: "Round edge on the parting line" },
    Sample { id: "coin", name: "Star coin", tests: "Shallow relief, open-face molds" },
    Sample { id: "pawn", name: "Chess pawn", tests: "Turned profile with necks (undercuts on a vertical pull)" },
    Sample { id: "torus", name: "Ring", tests: "Through-hole, best pull axis search" },
    Sample { id: "cup", name: "Cup with handle", tests: "Deep open cavity plus a handle loop" },
    Sample { id: "snowman", name: "Snowman", tests: "Figurine: stacked spheres, thin arms, nose, hat" },
    Sample { id: "hand", name: "Hand", tests: "Spread fingers, a bent finger, thin features" },
    Sample { id: "hollow_ball", name: "Hollow ball", tests: "Sealed inner cavity: must be flagged as not moldable" },
    Sample { id: "broken_ring", name: "Broken ring", tests: "Holes in the mesh: must be repaired first" },
];

pub fn build(be: &dyn GeometryBackend, id: &str) -> Result<Mesh> {
    let seg = 64;
    Ok(match id {
        "cube" => Mesh::cuboid(Aabb { min: Vec3::ZERO, max: Vec3::splat(30.0) }),
        "puck" => shapes::revolve(
            &[(0.0, 0.0), (17.0, 0.0), (19.5, 1.0), (20.0, 4.0), (20.0, 8.0), (19.5, 11.0), (17.0, 12.0), (0.0, 12.0)],
            seg,
            false,
        ),
        "coin" => {
            let disc = shapes::revolve(&[(0.0, 0.0), (19.0, 0.0), (20.0, 1.0), (20.0, 2.5), (19.0, 3.5), (0.0, 3.5)], seg, false);
            let rim = shapes::torus(Vec3::new(0.0, 0.0, 3.5), 18.0, 1.0, seg, 16);
            let star = shapes::extrude_star(&shapes::star_outline(Vec2::ZERO, 13.0, 5.5, 5), 3.0, 5.0);
            be.union_all(&[disc, rim, star])?
        }
        "pawn" => shapes::revolve(
            &[
                (0.0, 0.0),
                (12.0, 0.0),
                (12.0, 2.5),
                (10.5, 4.0),
                (9.0, 5.0),
                (6.5, 7.5),
                (5.0, 14.0),
                (4.3, 20.0),
                (8.0, 21.5),
                (8.0, 23.0),
                (4.5, 24.5),
                (5.5, 26.0),
                (7.3, 28.5),
                (8.0, 31.5),
                (7.4, 34.5),
                (5.6, 37.0),
                (3.0, 38.6),
                (0.0, 39.2),
            ],
            seg,
            false,
        ),
        "torus" => {
            // standing ring: the best pull is sideways, through the hole
            let t = shapes::torus(Vec3::ZERO, 16.0, 5.0, seg, 32);
            t.transformed(Mat4::from_translation(Vec3::new(0.0, 0.0, 21.0)) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2))
        }
        "cup" => {
            let body = shapes::revolve(
                &[(0.0, 0.0), (16.0, 0.0), (18.5, 2.0), (22.0, 40.0), (22.5, 41.0), (20.5, 41.0), (17.0, 5.0), (0.0, 5.0)],
                seg,
                false,
            );
            let handle = shapes::torus(Vec3::ZERO, 10.0, 2.8, 48, 20)
                .transformed(Mat4::from_translation(Vec3::new(22.0, 0.0, 22.0)) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2));
            be.union(&body, &handle)?
        }
        "snowman" => {
            let mut parts = vec![
                shapes::sphere(Vec3::new(0.0, 0.0, 13.0), 13.0, seg),
                shapes::sphere(Vec3::new(0.0, 0.0, 32.0), 9.5, seg),
                shapes::sphere(Vec3::new(0.0, 0.0, 46.5), 7.0, seg),
                shapes::cone(Vec3::new(0.0, -6.0, 47.0), Vec3::new(0.0, -13.0, 46.0), 1.8, 0.4, 24),
                shapes::cylinder(Vec3::new(0.0, 0.0, 51.5), Vec3::new(0.0, 0.0, 53.0), 8.5, seg),
                shapes::cylinder(Vec3::new(0.0, 0.0, 52.5), Vec3::new(0.0, 0.0, 60.0), 5.5, seg),
                // flat base so it stands and pours
                shapes::cylinder(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 3.0), 8.0, seg),
            ];
            for sx in [-1.0f32, 1.0] {
                parts.push(shapes::capsule(Vec3::new(7.0 * sx, 0.0, 34.0), Vec3::new(17.0 * sx, 0.0, 40.0), 1.6, 20));
                parts.push(shapes::capsule(Vec3::new(17.0 * sx, 0.0, 40.0), Vec3::new(20.0 * sx, 0.0, 45.0), 1.2, 20));
            }
            for z in [12.0f32, 19.0, 28.0, 33.0] {
                let r = if z < 25.0 { 13.0 } else { 9.5 };
                let zc = if z < 25.0 { 13.0 } else { 32.0 };
                let y = -((r * r - (z - zc) * (z - zc)).max(0.0)).sqrt();
                parts.push(shapes::sphere(Vec3::new(0.0, y + 0.4, z), 1.4, 20));
            }
            be.union_all(&parts)?
        }
        "hand" => {
            let mut pts = Vec::new();
            for &(x, y) in &[(-17.0, 0.0), (17.0, 0.0), (-17.0, 40.0), (17.0, 40.0)] {
                for d in shapes::fibonacci_dirs(40) {
                    pts.push(Vec3::new(x, y, 7.0) + Vec3::new(d.x * 6.5, d.y * 6.5, d.z * 6.0));
                }
            }
            let palm = be.hull(&pts)?;
            let c = |a: Vec3, b: Vec3, r: f32| shapes::capsule(a, b, r, 24);
            let mut parts = vec![palm];
            // fingers: (x at the knuckle, length, splay)
            for (i, &(x, len, splay)) in [(-15.0f32, 30.0f32, -0.25f32), (-5.0, 38.0, -0.08), (5.0, 41.0, 0.05), (15.0, 36.0, 0.2)]
                .iter()
                .enumerate()
            {
                let base = Vec3::new(x, 42.0, 7.0);
                let dir = Vec3::new(splay, 1.0, 0.0).normalize();
                if i == 1 {
                    // bent index finger, curling upward
                    let mid = base + dir * (len * 0.55);
                    let tip = mid + (dir * 0.6 + Vec3::Z * 0.8).normalize() * (len * 0.45);
                    parts.push(c(base, mid, 4.6));
                    parts.push(c(mid, tip, 4.2));
                } else {
                    parts.push(c(base, base + dir * len, 4.6 - (i == 0) as u8 as f32 * 0.5));
                }
            }
            // thumb
            let tb = Vec3::new(-20.0, 12.0, 7.0);
            let tm = tb + Vec3::new(-12.0, 8.0, 1.0);
            parts.push(c(tb, tm, 5.5));
            parts.push(c(tm, tm + Vec3::new(-5.0, 13.0, 1.5), 5.0));
            // wrist
            parts.push(c(Vec3::new(0.0, -2.0, 7.0), Vec3::new(0.0, -22.0, 7.0), 13.0));
            let m = be.union_all(&parts)?;
            let zmin = m.aabb().unwrap().min.z;
            m.translated(Vec3::new(0.0, 0.0, -zmin))
        }
        "hollow_ball" => {
            let outer = shapes::sphere(Vec3::new(0.0, 0.0, 18.0), 18.0, seg);
            let inner = shapes::sphere(Vec3::new(0.0, 0.0, 18.0), 14.0, seg);
            be.subtract(&outer, &inner)?
        }
        "broken_ring" => {
            let mut t = shapes::torus(Vec3::new(0.0, 0.0, 6.0), 16.0, 6.0, seg, 32);
            // knock out a few patches of triangles
            let mut keep = Vec::with_capacity(t.triangles.len());
            for (i, tri) in t.triangles.iter().enumerate() {
                let hole = (200..206).contains(&i) || (1500..1503).contains(&i) || i == 3000;
                if !hole {
                    keep.push(*tri);
                }
            }
            t.triangles = keep;
            t
        }
        _ => return Err(crate::MoldError::Preset(format!("no sample called {id}"))),
    })
}
