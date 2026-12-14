//! The mold types.

use glam::{Vec2, Vec3};

use super::features::{self as f, SEG};
use super::heightfield::HeightField;
use super::*;
use crate::bvh::Bvh;
use crate::{shapes, Aabb, GeometryBackend, Mesh, Result};

fn plane_z(z: f32) -> crate::backend::Plane {
    crate::backend::Plane { normal: Vec3::Z, offset: z }
}

fn part(name: &str, role: PartRole, mesh: Mesh, color: [f32; 3], explode: Vec3) -> MoldPart {
    MoldPart { name: name.into(), role, mesh, color, explode }
}

fn cast_part(m: &Mesh) -> MoldPart {
    part("Cast (preview)", PartRole::Cast, m.clone(), COLOR_CAST, Vec3::ZERO)
}

/// Pour channel and vents through the walls of `outer`.
fn pour_and_vents(m: &Mesh, bvh: &Bvh, outer: &Aabb, s: &MoldSettings) -> (Vec<Mesh>, Vec<Vec3>, f::PourSite) {
    let site = f::pour_site(m, bvh, true);
    let wall = f::extent(outer, site.dir);
    let mut cutters = f::sprue_at(&site, wall, s.sprue_radius, s.funnel_radius);
    let (vents, v) = f::vents_along(m, &site, s.max_vents, s.vent_radius, wall, s.sprue_radius + s.vent_radius + 4.0);
    cutters.extend(v);
    (cutters, vents, site)
}

fn vent_text(n: usize, s: &MoldSettings) -> String {
    match n {
        0 if s.max_vents == 0 => "no vents (turned off)".into(),
        0 => "no vents needed: air leaves through the pour hole".into(),
        1 => "1 vent at a trapped-air high point".into(),
        n => format!("{n} vents at trapped-air high points"),
    }
}

fn pour_note(site: &f::PourSite) -> String {
    let side = match (site.dir.x.round() as i32, site.dir.y.round() as i32, site.dir.z.round() as i32) {
        (0, 0, 1) => "the top",
        (0, 0, -1) => "the bottom (turn the mold over to pour)",
        _ => "the side (stand the mold on end to pour)",
    };
    if site.flat {
        format!("Pour hole enters the model's flat face, from {side}")
    } else {
        format!("Pour hole enters the model's highest point, from {side}")
    }
}

/// Two-part block mold, flat or contoured parting.
pub fn block(be: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings, contoured: bool) -> Result<MoldResult> {
    let (frame, m) = mold_frame(model, pull, s.shrink_pct)?;
    let bvh = Bvh::new(&m);
    let mb = m.aabb().unwrap();
    let block = mb.expanded(s.wall);
    let zp = f::best_parting_z(&m);
    let (mut cutters, vents, site) = pour_and_vents(&m, &bvh, &block, s);
    cutters.push(m.clone());
    cutters.extend(f::pry_slots(&block, zp));
    let cavity = be.subtract_all(&Mesh::cuboid(block), &cutters)?;

    let r = s.key_radius.min(s.wall * 0.35);
    let (upper, lower, spots, mut notes) = if contoured {
        let hf = HeightField::build(&bvh, &block, zp, r + 1.5);
        let slab = hf.slab(block.min.z - 1.0);
        let lower = be.intersect(&cavity, &slab)?;
        let upper = be.subtract(&cavity, &slab)?;
        let spots: Vec<Vec3> = f::key_spots(&block, zp, s.wall * 0.5, r, &bvh, 1.0)
            .into_iter()
            .map(|p| p.truncate().extend(hf.at(p.truncate())))
            .collect();
        (upper, lower, spots, vec!["Parting surface follows the model's outline".to_string()])
    } else {
        let (upper, lower) = be.split(&cavity, plane_z(zp))?;
        let spots = f::key_spots(&block, zp, s.wall * 0.5, r, &bvh, 1.0);
        (upper, lower, spots, vec![format!("Flat parting {:.1} mm above the model's base", zp - mb.min.z)])
    };
    let (upper, lower) = f::apply_keys(be, &upper, &lower, &spots, r, s.clearance)?;
    notes.push(format!("{} registration keys, {}", spots.len(), vent_text(vents.len(), s)));
    notes.push(pour_note(&site));
    let mut warnings = Vec::new();
    if !contoured {
        let locked = f::locked_frac(&m, zp);
        if locked > 0.01 {
            warnings.push(format!("{:.0}% of the surface locks into a flat cut: use the shaped cut, more parts or silicone", locked * 100.0));
        }
    }
    if spots.len() < 3 {
        warnings.push("Fewer than 3 keys fit: raise the wall thickness".into());
    }
    Ok(MoldResult {
        kind: if contoured { MoldKind::Contoured } else { MoldKind::Block },
        parts: vec![
            part("Top half", PartRole::Mold, upper, COLOR_A, Vec3::Z),
            part("Bottom half", PartRole::Mold, lower, COLOR_B, -Vec3::Z),
            cast_part(&m),
        ],
        frame,
        parting_z: Some(zp),
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: 0.0,
        notes,
        warnings,
    })
}

/// Four-part block: split at the parting height, then down the middle.
pub fn multipart(be: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    let (frame, m) = mold_frame(model, pull, s.shrink_pct)?;
    let bvh = Bvh::new(&m);
    let mb = m.aabb().unwrap();
    let block = mb.expanded(s.wall);
    let zp = f::best_parting_z(&m);
    // second cut across the longer horizontal side, through the middle
    let along_x = mb.size().x >= mb.size().y;
    let (axis, perp) = if along_x { (Vec3::X, Vec3::Y) } else { (Vec3::Y, Vec3::X) };
    let mid = block.center().dot(axis);
    let (mut cutters, vents, site) = pour_and_vents(&m, &bvh, &block, s);
    cutters.push(m.clone());
    let cavity = be.subtract_all(&Mesh::cuboid(block), &cutters)?;
    let r = s.key_radius.min(s.wall * 0.35);
    let (upper, lower) = be.split(&cavity, plane_z(zp))?;
    let zkeys = f::key_spots(&block, zp, s.wall * 0.5, r, &bvh, 1.0);
    let zkeys: Vec<Vec3> = zkeys.into_iter().filter(|p| (p.dot(axis) - mid).abs() > r + 2.0).collect();
    let (upper, lower) = f::apply_keys(be, &upper, &lower, &zkeys, r, s.clearance)?;
    let cut = crate::backend::Plane { normal: axis, offset: mid };
    let (u_pos, u_neg) = be.split(&upper, cut)?;
    let (l_pos, l_neg) = be.split(&lower, cut)?;
    // keys across the vertical cut, near the outer walls of each layer
    let lo = block.min.dot(perp) + s.wall * 0.5;
    let hi = block.max.dot(perp) - s.wall * 0.5;
    let at = |p: f32, z: f32| axis * mid + perp * p + Vec3::Z * z;
    let ztop = (zp + block.max.z) * 0.5;
    let zbot = (zp + block.min.z) * 0.5;
    let keep = |v: Vec<Vec3>| -> Vec<Vec3> {
        v.into_iter().filter(|p| bvh.distance(*p, r + 2.0) > r + 1.0 && !bvh.inside(*p)).collect()
    };
    let tk = keep(vec![at(lo, ztop), at(hi, ztop)]);
    let bk = keep(vec![at(lo, zbot), at(hi, zbot)]);
    // bumps on the negative side, sockets on the positive side
    let (u_pos, u_neg) = f::apply_keys(be, &u_pos, &u_neg, &tk, r, s.clearance)?;
    let (l_pos, l_neg) = f::apply_keys(be, &l_pos, &l_neg, &bk, r, s.clearance)?;
    let e = |a: Vec3, z: f32| (a + Vec3::Z * z).normalize();
    Ok(MoldResult {
        kind: MoldKind::MultiPart,
        parts: vec![
            part("Top, side A", PartRole::Mold, u_pos, COLOR_A, e(axis, 1.0)),
            part("Top, side B", PartRole::Mold, u_neg, COLOR_C, e(-axis, 1.0)),
            part("Bottom, side A", PartRole::Mold, l_pos, COLOR_B, e(axis, -1.0)),
            part("Bottom, side B", PartRole::Mold, l_neg, COLOR_D, e(-axis, -1.0)),
            cast_part(&m),
        ],
        frame,
        parting_z: Some(zp),
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: 0.0,
        notes: vec![format!(
            "Split at {:.1} mm and across the {} axis; {} + {} keys, {}",
            zp - mb.min.z,
            if along_x { "X" } else { "Y" },
            zkeys.len(),
            tk.len() + bk.len(),
            vent_text(vents.len(), s)
        ), pour_note(&site)],
        warnings: vec![],
    })
}

/// Flange plate at the parting height with bolt holes at its corners.
fn flange(outer: &Aabb, zp: f32, width: f32, thick: f32) -> (Mesh, Vec<Vec2>, Aabb) {
    let b = Aabb {
        min: Vec3::new(outer.min.x - width, outer.min.y - width, zp - thick),
        max: Vec3::new(outer.max.x + width, outer.max.y + width, zp + thick),
    };
    let i = width * 0.5;
    let spots = vec![
        Vec2::new(b.min.x + i, b.min.y + i),
        Vec2::new(b.max.x - i, b.min.y + i),
        Vec2::new(b.max.x - i, b.max.y - i),
        Vec2::new(b.min.x + i, b.max.y - i),
    ];
    (Mesh::cuboid(b), spots, b)
}

/// Thin two-part shell that follows the model, with a bolted flange.
pub fn shell(be: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    let (frame, m) = mold_frame(model, pull, s.shrink_pct)?;
    let bvh = Bvh::new(&m);
    let zp = f::best_parting_z(&m);
    let t = s.shell.max(2.0) + 1.0;
    let outer = f::offset(be, &m, &bvh, t)?;
    let ob = outer.aabb().unwrap();
    let thick = (s.shell * 0.75).max(2.0);
    let (plate, bolts, fb) = flange(&ob, zp, s.flange, thick);
    let mut solids = vec![outer, plate];
    // a boss around the pour hole so the funnel has wall around it
    let site = f::pour_site(&m, &bvh, true);
    let wall = f::extent(&ob, site.dir) + 4.0;
    if s.sprue_radius > 0.0 {
        let out = wall - site.point.dot(site.dir);
        solids.push(shapes::cylinder(site.point, site.point + site.dir * out, s.funnel_radius + t, SEG));
    }
    let body = be.union_all(&solids)?;
    let mut cutters = f::sprue_at(&site, wall, s.sprue_radius, s.funnel_radius);
    let (vents, v) = f::vents_along(&m, &site, s.max_vents, s.vent_radius, wall, s.sprue_radius + s.vent_radius + 4.0);
    cutters.extend(v);
    cutters.push(m.clone());
    cutters.extend(f::bolt_holes(&bolts, fb.min.z, fb.max.z, s.bolt_d));
    let body = be.subtract_all(&body, &cutters)?;
    let (upper, lower) = be.split(&body, plane_z(zp))?;
    // keys on the flange, between the bolts
    let r = (thick * 0.8).min(3.0);
    let mid = |a: Vec2, b: Vec2| ((a + b) * 0.5).extend(zp);
    let spots: Vec<Vec3> = vec![mid(bolts[0], bolts[1]), mid(bolts[2], bolts[3])]
        .into_iter()
        .filter(|p| bvh.distance(*p, r + 3.0) > r + 2.0)
        .collect();
    let (upper, lower) = f::apply_keys(be, &upper, &lower, &spots, r, s.clearance)?;
    Ok(MoldResult {
        kind: MoldKind::Shell,
        parts: vec![
            part("Top shell", PartRole::Mold, upper, COLOR_A, Vec3::Z),
            part("Bottom shell", PartRole::Mold, lower, COLOR_B, -Vec3::Z),
            cast_part(&m),
        ],
        frame,
        parting_z: Some(zp),
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: 0.0,
        notes: vec![
            format!("{t:.1} mm shell, 4 bolt holes for M3 ({:.1} mm), {}", s.bolt_d, vent_text(vents.len(), s)),
            pour_note(&site),
            "Stand it in a box of rice or sand while pouring".into(),
        ],
        warnings: vec![],
    })
}

/// Direction of the model's biggest flat face that lies on its outside
/// (a face inside a cup does not count: the mold core there would be loose).
fn flat_side_up(m: &Mesh) -> (Vec3, f32) {
    use std::collections::HashMap;
    let tol = m.aabb().map(|b| b.diagonal() * 0.01).unwrap_or(0.1).max(0.05);
    let mut bins: HashMap<(i32, i32, i32), (Vec3, f32)> = HashMap::new();
    for t in 0..m.triangles.len() {
        let n = m.face_normal(t);
        let k = ((n.x * 20.0).round() as i32, (n.y * 20.0).round() as i32, (n.z * 20.0).round() as i32);
        let e = bins.entry(k).or_insert((Vec3::ZERO, 0.0));
        e.0 += n * m.face_area(t);
    }
    // area of each direction that sits at the model's extreme along it
    let mut best = (Vec3::Z, 0.0f32);
    for (dir, _) in bins.values() {
        let d = dir.normalize_or_zero();
        if d == Vec3::ZERO {
            continue;
        }
        let ext = m.positions.iter().map(|p| p.dot(d)).fold(f32::MIN, f32::max);
        let mut area = 0.0;
        for t in 0..m.triangles.len() {
            if m.face_normal(t).dot(d) < 0.99 {
                continue;
            }
            let [a, b, c] = m.tri(t);
            if ((a + b + c) / 3.0).dot(d) >= ext - tol {
                area += m.face_area(t);
            }
        }
        if area > best.1 {
            best = (d, area);
        }
    }
    (best.0, best.1 / m.area().max(1e-9))
}

/// How well a model suits an open-face mold: (flat top share of the surface,
/// share of the surface that overhangs and would lock the cast).
pub fn open_face_fit(model: &Mesh) -> (f32, f32) {
    let (up, flat) = flat_side_up(model);
    let Ok((_, m)) = mold_frame(model, up, 0.0) else { return (0.0, 1.0) };
    let Some(mb) = m.aabb() else { return (0.0, 1.0) };
    let (mut trapped, mut total) = (0.0, 0.0);
    for t in 0..m.triangles.len() {
        let n = m.face_normal(t);
        let a = m.face_area(t);
        total += a;
        let [p0, p1, p2] = m.tri(t);
        if n.z > 0.05 && (p0.z + p1.z + p2.z) / 3.0 < mb.max.z - 0.05 {
            trapped += a;
        }
    }
    (flat, trapped / total.max(1e-9))
}

/// One-piece open-top mold: the model's flattest side becomes the open top.
pub fn open_face(be: &dyn GeometryBackend, model: &Mesh, s: &MoldSettings) -> Result<MoldResult> {
    // Material comes out upward, so the flat face must point up: pull = flat normal.
    let (up, flat_area) = match s.pull {
        Some(p) => (p, 1.0),
        None => flat_side_up(model),
    };
    let (frame, m) = mold_frame(model, up, s.shrink_pct)?;
    let bvh = Bvh::new(&m);
    let mb = m.aabb().unwrap();
    let wall = s.wall.min(12.0);
    let block = Aabb {
        min: mb.min - Vec3::new(wall, wall, wall * 0.6),
        max: Vec3::new(mb.max.x + wall, mb.max.y + wall, mb.max.z - 0.02),
    };
    let mold = be.subtract(&Mesh::cuboid(block), &m)?;
    // The cast lifts straight up, so any face that looks up and is not the
    // open top has mold above it and locks the cast in.
    let _ = &bvh;
    let mut trapped = 0.0;
    let mut total = 0.0;
    for t in 0..m.triangles.len() {
        let n = m.face_normal(t);
        let a = m.face_area(t);
        total += a;
        let [p0, p1, p2] = m.tri(t);
        let cz = (p0.z + p1.z + p2.z) / 3.0;
        if n.z > 0.05 && cz < mb.max.z - 0.05 {
            trapped += a;
        }
    }
    let mut warnings = Vec::new();
    if flat_area < 0.03 {
        warnings.push("The model has no flat side to leave open, so most of it is buried: an open-face mold does not suit it".into());
    }
    let frac = trapped / total.max(1e-9);
    if frac > 0.01 {
        warnings.push(format!("{:.0}% of the surface overhangs: a rigid open mold won't release it, use silicone", frac * 100.0));
    }
    Ok(MoldResult {
        kind: MoldKind::OpenFace,
        parts: vec![part("Open mold", PartRole::Mold, mold, COLOR_A, Vec3::ZERO), cast_part(&m)],
        frame,
        parting_z: None,
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: 0.0,
        notes: vec!["Flattest side of the model faces up as the open top; pour to the rim".into()],
        warnings,
    })
}

/// Master copy with a stem, used to hang or stand the model in silicone.
fn master_with_stem(be: &dyn GeometryBackend, m: &Mesh, from: Vec3, to: Vec3, r: f32) -> Result<Mesh> {
    be.union(m, &shapes::cylinder(from, to, r, SEG))
}

/// Printed box and base for pouring a one-piece silicone block mold.
pub fn pour_box(be: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    // The stem goes on the model's flat face (or its top point), turned to
    // face down; once the silicone block is flipped, it is the pour hole.
    let _ = pull;
    let bvh0 = Bvh::new(model);
    let site0 = f::pour_site(model, &bvh0, true);
    let (frame, m) = mold_frame(model, -site0.dir, s.shrink_pct)?;
    let mb = m.aabb().unwrap();
    let sil = s.silicone.max(3.0);
    let wall = s.shell.max(2.4);
    let floor_top = mb.min.z - sil;
    let interior = Aabb {
        min: Vec3::new(mb.min.x - sil, mb.min.y - sil, floor_top),
        max: Vec3::new(mb.max.x + sil, mb.max.y + sil, mb.max.z + sil),
    };
    // stem from the pour site down to the base, into a socket
    let low = frame.transform_point3(site0.point);
    let stem_r = s.sprue_radius.max(3.0);
    let base_t = 3.0;
    let master = master_with_stem(be, &m, low + Vec3::Z * stem_r.min(1.5), Vec3::new(low.x, low.y, floor_top - base_t + 1.0), stem_r)?;
    let c = s.clearance;
    let plate = Mesh::cuboid(Aabb {
        min: Vec3::new(interior.min.x - wall - 3.0, interior.min.y - wall - 3.0, floor_top - base_t - 2.0),
        max: Vec3::new(interior.max.x + wall + 3.0, interior.max.y + wall + 3.0, floor_top - base_t),
    });
    let plug = Mesh::cuboid(Aabb {
        min: Vec3::new(interior.min.x + c, interior.min.y + c, floor_top - base_t - 0.5),
        max: Vec3::new(interior.max.x - c, interior.max.y - c, floor_top),
    });
    let socket = shapes::cylinder(
        Vec3::new(low.x, low.y, floor_top - base_t - 0.01),
        Vec3::new(low.x, low.y, floor_top + 0.5),
        stem_r + c,
        SEG,
    );
    let base = be.subtract(&be.union(&plate, &plug)?, &socket)?;
    let tube_outer = Mesh::cuboid(Aabb {
        min: Vec3::new(interior.min.x - wall, interior.min.y - wall, floor_top - base_t),
        max: Vec3::new(interior.max.x + wall, interior.max.y + wall, interior.max.z + 3.0),
    });
    let tube_inner = Mesh::cuboid(Aabb {
        min: interior.min - Vec3::Z * (base_t + 1.0),
        max: interior.max + Vec3::Z * 4.0,
    });
    let walls = be.subtract(&tube_outer, &tube_inner)?;
    let box_vol = interior.size().x * interior.size().y * interior.size().z;
    let silicone_vol = (box_vol - master.signed_volume()).max(0.0);
    let silicone_preview = be.subtract(&Mesh::cuboid(interior), &master)?;
    Ok(MoldResult {
        kind: MoldKind::PourBox,
        parts: vec![
            part("Box walls", PartRole::Mold, walls, COLOR_A, Vec3::new(0.0, 1.0, 0.6).normalize()),
            part("Base", PartRole::Mold, base, COLOR_B, -Vec3::Z),
            part("Master with stem", PartRole::Master, master, COLOR_MASTER, Vec3::ZERO),
            part("Silicone (pour)", PartRole::Silicone, silicone_preview, COLOR_SILICONE, Vec3::new(1.0, 0.0, 0.4).normalize()),
        ],
        frame,
        parting_z: None,
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: silicone_vol,
        notes: vec![
            format!("{sil:.0} mm of silicone all round; the stem leaves the pour hole"),
            pour_note(&f::PourSite { dir: Vec3::Z, ..site0 }),
            "Print the master, push its stem into the base socket, slide the walls over the base, seal the seam, pour silicone".into(),
            "Once cured, cut the silicone block open along one side to take the master out".into(),
        ],
        warnings: vec![],
    })
}

/// Silicone glove of even thickness inside a printed two-part mother mold.
pub fn mother(be: &dyn GeometryBackend, model: &Mesh, pull: Vec3, s: &MoldSettings) -> Result<MoldResult> {
    let (frame, m) = mold_frame(model, pull, s.shrink_pct)?;
    let bvh = Bvh::new(&m);
    let zp = f::best_parting_z(&m);
    let sil = s.silicone.max(3.0);
    let t = s.shell.max(2.4) + 0.6;
    let mut skins = f::offsets(be, &m, &bvh, &[sil, sil + t])?;
    let outer = skins.pop().unwrap();
    let inner = skins.pop().unwrap();
    let ob = outer.aabb().unwrap();
    let thick = (t * 0.8).max(2.0);
    let (plate, bolts, fb) = flange(&ob, zp, s.flange, thick);
    let shell = be.subtract(&be.union(&outer, &plate)?, &inner)?;

    // master hangs from a stem at its pour site; the stem later becomes the pour hole
    let site = f::pour_site(&m, &bvh, true);
    let d = site.dir;
    let top = site.point;
    let stem_r = s.sprue_radius.max(3.0);
    let stem_end = top + d * (f::extent(&ob, d) - top.dot(d) + 10.0);
    let master = master_with_stem(be, &m, top - d * stem_r.min(1.5), stem_end, stem_r)?;
    let stem_hole = shapes::cylinder(top, stem_end + d, stem_r + s.clearance, SEG);

    // silicone pour hole and vents: high points of the silicone layer (with
    // the stem up), away from the stem
    let isite = f::PourSite { point: top + d * sil, ..site };
    let (pts, _) = f::vents_along(&inner, &isite, 3, 1.0, 0.0, stem_r + s.clearance + 4.0 + 3.0);
    let mut cutters = vec![stem_hole];
    cutters.extend(bolts_and(&bolts, &fb, s));
    let wall = f::extent(&ob, d) + 2.0;
    for (i, p) in pts.iter().enumerate() {
        let r = if i == 0 { 4.0 } else { s.vent_radius.max(1.0) };
        cutters.push(shapes::cylinder(*p - d * 2.0, *p + d * (wall - p.dot(d)), r, SEG));
    }
    let shell = be.subtract_all(&shell, &cutters)?;
    let (upper, lower) = be.split(&shell, plane_z(zp))?;
    let r = (thick * 0.8).min(3.0);
    let mid = |a: Vec2, b: Vec2| ((a + b) * 0.5).extend(zp);
    let spots = vec![mid(bolts[0], bolts[1]), mid(bolts[2], bolts[3])];
    let (upper, lower) = f::apply_keys(be, &upper, &lower, &spots, r, s.clearance)?;
    let silicone = be.subtract(&inner, &master)?;
    let silicone_vol = silicone.signed_volume();
    let mut warnings = Vec::new();
    if pts.is_empty() {
        warnings.push("No clear spot for a separate silicone pour hole: pour through the stem gap".into());
    }
    Ok(MoldResult {
        kind: MoldKind::Mother,
        parts: vec![
            part("Mother top", PartRole::Mold, upper, COLOR_A, Vec3::Z),
            part("Mother bottom", PartRole::Mold, lower, COLOR_B, -Vec3::Z),
            part("Master with stem", PartRole::Master, master, COLOR_MASTER, Vec3::ZERO),
            part("Silicone glove (pour)", PartRole::Silicone, silicone, COLOR_SILICONE, Vec3::new(1.0, 0.0, 0.0)),
        ],
        frame,
        parting_z: Some(zp),
        cavity_volume_mm3: m.signed_volume(),
        silicone_volume_mm3: silicone_vol,
        notes: vec![
            format!("{sil:.0} mm silicone layer inside a {t:.1} mm printed mother mold with an M3 bolt flange"),
            pour_note(&site),
            "1) Print the mother halves and the master. 2) Bolt the halves round the master, stem up through the top hole. 3) Pour silicone through the large hole until it shows at the vents. 4) Cure, open, cut the glove along the parting line, take the master out. 5) Put the glove back in the mother and cast through the stem hole".into(),
        ],
        warnings,
    })
}

fn bolts_and(bolts: &[Vec2], fb: &Aabb, s: &MoldSettings) -> Vec<Mesh> {
    f::bolt_holes(bolts, fb.min.z, fb.max.z, s.bolt_d)
}
