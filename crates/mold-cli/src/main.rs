//! `mold`: check a model, build molds, and render screenshot galleries.
//!
//! mold samples DIR                      write the built-in test models as STL
//! mold check MODEL.stl                  moldability report (JSON)
//! mold make MODEL.stl [opts] --out DIR  build one mold, write part STLs + report
//! mold gallery DIR [opts]               every sample x every mold type, with PNGs
//! mold advise MODEL.stl [opts]          best mold types for a material (or --all)
//!
//! Options: --kind K  --kinds a,b  --material M  --printer P  --print PLA|PETG|ABS|PC|resin|hightemp_resin
//!          --samples a,b  --size WxH  --threads N  --no-png  --all  --md FILE

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{anyhow, bail, Context, Result};
use glam::{Mat4, Vec3};
use mold_core::advice::{advise, rank_kinds, PrintMat};
use mold_core::analysis::{analyze, Analysis, CheckSettings, Finding, Severity, Verdict};
use mold_core::mold::{generate, MoldKind, MoldResult, MoldSettings, PartRole};
use mold_core::presets::{Material, Presets, Printer};
use mold_core::repair::topology;
use mold_core::{io, samples, GeometryBackend, Plane};
use mold_manifold::ManifoldBackend;
use mold_render::headless::Headless;
use mold_render::{views, OrbitCamera, Scene};
use serde::Serialize;

struct Args {
    cmd: String,
    pos: Vec<String>,
    opts: BTreeMap<String, String>,
}

fn parse_args() -> Args {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut pos = Vec::new();
    let mut opts = BTreeMap::new();
    let rest: Vec<String> = it.collect();
    let mut i = 0;
    while i < rest.len() {
        if let Some(k) = rest[i].strip_prefix("--") {
            let v = rest.get(i + 1).filter(|v| !v.starts_with("--")).cloned();
            if v.is_some() {
                i += 1;
            }
            opts.insert(k.to_string(), v.unwrap_or_else(|| "true".into()));
        } else {
            pos.push(rest[i].clone());
        }
        i += 1;
    }
    Args { cmd, pos, opts }
}

fn main() -> Result<()> {
    let a = parse_args();
    let presets = Presets::builtin();
    match a.cmd.as_str() {
        "samples" => {
            let dir = PathBuf::from(a.pos.first().ok_or_else(|| anyhow!("mold samples DIR"))?);
            std::fs::create_dir_all(&dir)?;
            for s in &samples::SAMPLES {
                let m = samples::build(&ManifoldBackend, s.id)?;
                io::save_stl(&m, dir.join(format!("{}.stl", s.id)))?;
                println!("{:12} {:6} triangles  {}", s.id, m.triangles.len(), s.tests);
            }
            Ok(())
        }
        "check" => {
            let m = io::load_stl(a.pos.first().ok_or_else(|| anyhow!("mold check MODEL.stl"))?)?;
            let an = analyze(&m, &CheckSettings::default());
            println!("{}", serde_json::to_string_pretty(&an)?);
            Ok(())
        }
        "make" => make(&a, &presets),
        "gallery" => gallery(&a, &presets),
        "advise" => advise_cmd(&a, &presets),
        _ => {
            eprintln!("{}", include_str!("main.rs").lines().take(10).map(|l| l.trim_start_matches("//! ")).collect::<Vec<_>>().join("\n"));
            bail!("unknown command {:?}", a.cmd)
        }
    }
}

fn print_mat(a: &Args, pr: &Printer) -> Result<PrintMat> {
    match a.opts.get("print") {
        Some(s) => PrintMat::from_id(s).ok_or_else(|| anyhow!("bad --print {s}")),
        None => Ok(PrintMat::default_for(pr.tech)),
    }
}

fn material<'a>(p: &'a Presets, id: &str) -> Result<&'a Material> {
    p.material(id).ok_or_else(|| anyhow!("no material {id}"))
}

fn printer<'a>(p: &'a Presets, id: &str) -> Result<&'a Printer> {
    p.printer(id).ok_or_else(|| anyhow!("no printer {id}"))
}

/// The material each mold type is shown with in the gallery.
fn default_material(kind: MoldKind) -> &'static str {
    match kind {
        MoldKind::Block | MoldKind::Contoured | MoldKind::MultiPart | MoldKind::Shell => "epoxy",
        MoldKind::OpenFace => "plaster",
        MoldKind::PourBox => "soap_mp",
        MoldKind::Mother => "casting_wax",
    }
}

#[derive(Serialize)]
struct PartReport {
    name: String,
    role: String,
    triangles: usize,
    volume_cm3: f32,
    size_mm: [f32; 3],
    closed: bool,
    pieces: usize,
    fits_bed: bool,
}

#[derive(Serialize)]
struct MoldReport {
    sample: String,
    kind: String,
    material: String,
    printer: String,
    ok: bool,
    error: Option<String>,
    seconds: f32,
    cast_g: f32,
    silicone_g: f32,
    parts: Vec<PartReport>,
    print_material: String,
    advice: Vec<Finding>,
    notes: Vec<String>,
    warnings: Vec<String>,
    problems: Vec<String>,
}

fn check_parts(r: &MoldResult, pr: &Printer) -> (Vec<PartReport>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for p in &r.parts {
        let topo = topology(&p.mesh);
        let size = p.mesh.aabb().map(|b| b.size()).unwrap_or(Vec3::ZERO);
        let mut dims = size.to_array();
        dims.sort_by(f32::total_cmp);
        let mut bed = pr.bed;
        bed.sort_by(f32::total_cmp);
        let fits = dims.iter().zip(bed.iter()).all(|(d, b)| d <= b);
        let vol = p.mesh.signed_volume();
        if p.role != PartRole::Cast {
            if !topo.is_closed_manifold() {
                problems.push(format!("{} is not a closed solid", p.name));
            }
            if p.mesh.is_empty() || vol <= 0.0 {
                problems.push(format!("{} is empty or inside out", p.name));
            }
            let comps = ManifoldBackend.components(&p.mesh).unwrap_or_default();
            if p.role == PartRole::Mold && comps.len() > 1 {
                let vols: Vec<String> = comps.iter().map(|c| format!("{:.3}", c.signed_volume() / 1000.0)).collect();
                problems.push(format!("{} came out in {} pieces ({} cm3)", p.name, comps.len(), vols.join(", ")));
            }
            if matches!(p.role, PartRole::Mold | PartRole::Master) && !fits {
                problems.push(format!("{} does not fit the {} bed", p.name, pr.name));
            }
        }
        out.push(PartReport {
            name: p.name.clone(),
            role: format!("{:?}", p.role),
            triangles: p.mesh.triangles.len(),
            volume_cm3: vol / 1000.0,
            size_mm: size.to_array(),
            closed: topo.is_closed_manifold(),
            pieces: ManifoldBackend.components(&p.mesh).map(|c| c.len()).unwrap_or(0),
            fits_bed: fits,
        });
    }
    (out, problems)
}

fn build_one(
    be: &dyn GeometryBackend,
    an: &Analysis,
    kind: MoldKind,
    mat: &Material,
    pr: &Printer,
) -> Result<MoldResult> {
    if an.verdict == Verdict::NotMoldable {
        bail!("refused: {}", an.findings.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("; "));
    }
    let s = MoldSettings::from_presets(kind, mat, pr, an.size);
    Ok(generate(be, &an.mesh, an.best_axis.dir, &s)?)
}

fn write_parts(r: &MoldResult, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for p in &r.parts {
        if p.role == PartRole::Cast {
            continue;
        }
        let name = p.name.to_lowercase().replace([' ', ','], "_").replace(['(', ')'], "");
        io::save_stl(&p.mesh, dir.join(format!("{name}.stl")))?;
    }
    Ok(())
}

fn size_opt(a: &Args) -> [u32; 2] {
    a.opts
        .get("size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
        .unwrap_or([960, 720])
}

const BG: [f64; 3] = [0.012, 0.014, 0.018];

fn cam(yaw: f32, pitch: f32) -> OrbitCamera {
    OrbitCamera { yaw, pitch, ..Default::default() }
}

fn render_mold(h: &Headless, r: &MoldResult, dir: &Path, size: [u32; 2]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let ex = views::exploded_scene(r, true);
    let p = dir.join("exploded.png");
    h.render_framed(&ex, cam(-0.95, 0.42), size, BG)?.save(&p)?;
    out.push(p);
    let molds = r.parts.iter().filter(|p| p.role == PartRole::Mold).count();
    if matches!(r.kind, MoldKind::OpenFace | MoldKind::PourBox) {
        // cut everything in half to show the inside
        let all = r.parts.iter().filter_map(|p| p.mesh.aabb()).reduce(|a, b| a.union(&b)).unwrap();
        let cut = Plane { normal: Vec3::Y, offset: all.center().y };
        let mut sc = Scene::new();
        for p in &r.parts {
            if r.kind == MoldKind::OpenFace || p.role != PartRole::Cast {
                let (far, _) = ManifoldBackend.split(&p.mesh, cut)?;
                sc.add(&far, Mat4::IDENTITY, p.color);
            }
        }
        let p = dir.join("open.png");
        h.render_framed(&sc, cam(-1.25, 0.3), size, BG)?.save(&p)?;
        out.push(p);
    } else if molds >= 2 {
        let p = dir.join("open.png");
        h.render_framed(&views::open_scene(r), cam(-1.35, 0.95), size, BG)?.save(&p)?;
        out.push(p);
    }
    Ok(out)
}

fn make(a: &Args, presets: &Presets) -> Result<()> {
    let path = a.pos.first().ok_or_else(|| anyhow!("mold make MODEL.stl --kind K --out DIR"))?;
    let kind = MoldKind::from_id(a.opts.get("kind").map(String::as_str).unwrap_or("block")).ok_or_else(|| anyhow!("bad --kind"))?;
    let mat = material(presets, a.opts.get("material").map(String::as_str).unwrap_or(default_material(kind)))?;
    let pr = printer(presets, a.opts.get("printer").map(String::as_str).unwrap_or("fdm_generic"))?;
    let pm = print_mat(a, pr)?;
    let out = PathBuf::from(a.opts.get("out").cloned().unwrap_or_else(|| "mold-out".into()));
    let m = io::load_stl(path)?;
    let an = analyze(&m, &CheckSettings { min_feature: mat.min_feature_mm, min_draft_deg: mat.min_draft_deg, ..Default::default() });
    println!("{}: {}", an.verdict.label(), an.findings.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("; "));
    let adv = advise(&an, kind, mat, pr, pm);
    for f in &adv {
        println!("  {:?}: {}", f.severity, f.text);
    }
    if adv.iter().any(|f| f.severity == Severity::Block) && !a.opts.contains_key("force") {
        bail!("this mold type won't work with {} (use --force to build it anyway)", mat.name);
    }
    let t = Instant::now();
    let r = build_one(&ManifoldBackend, &an, kind, mat, pr)?;
    write_parts(&r, &out)?;
    let (parts, problems) = check_parts(&r, pr);
    let (cast_g, silicone_g) = r.amounts(mat);
    let rep = MoldReport {
        sample: path.clone(),
        kind: kind.id().into(),
        material: mat.id.clone(),
        printer: pr.id.clone(),
        ok: problems.is_empty(),
        error: None,
        seconds: t.elapsed().as_secs_f32(),
        cast_g,
        silicone_g,
        parts,
        print_material: pm.id().into(),
        advice: adv,
        notes: r.notes.clone(),
        warnings: r.warnings.clone(),
        problems,
    };
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&rep)?)?;
    if !a.opts.contains_key("no-png") {
        let h = Headless::new()?;
        render_mold(&h, &r, &out, size_opt(a))?;
    }
    println!("{}", serde_json::to_string_pretty(&rep)?);
    Ok(())
}

#[derive(Serialize)]
struct SampleReport {
    id: String,
    name: String,
    tests: String,
    triangles: usize,
    verdict: String,
    findings: Vec<String>,
    best_axis: [f32; 3],
    undercut_pct: f32,
    analysis_seconds: f32,
}

fn gallery(a: &Args, presets: &Presets) -> Result<()> {
    let root = PathBuf::from(a.pos.first().ok_or_else(|| anyhow!("mold gallery DIR"))?);
    let pr = printer(presets, a.opts.get("printer").map(String::as_str).unwrap_or("bambu_x1"))?;
    let only: Option<Vec<String>> = a.opts.get("samples").map(|s| s.split(',').map(String::from).collect());
    let kinds: Vec<MoldKind> = match a.opts.get("kinds") {
        Some(s) => s.split(',').map(|k| MoldKind::from_id(k).ok_or_else(|| anyhow!("bad kind {k}"))).collect::<Result<_>>()?,
        None => MoldKind::ALL.to_vec(),
    };
    let pm = print_mat(a, pr)?;
    let size = size_opt(a);
    let threads: usize = a.opts.get("threads").and_then(|t| t.parse().ok()).unwrap_or(4);
    let be = ManifoldBackend;
    std::fs::create_dir_all(root.join("models"))?;

    // 1. models and analysis
    let mut models = Vec::new();
    let mut sample_reports = Vec::new();
    for s in samples::SAMPLES.iter().filter(|s| only.as_ref().is_none_or(|o| o.iter().any(|x| x == s.id))) {
        let m = samples::build(&be, s.id).with_context(|| format!("building {}", s.id))?;
        io::save_stl(&m, root.join("models").join(format!("{}.stl", s.id)))?;
        let t = Instant::now();
        let an = analyze(&m, &CheckSettings::default());
        let secs = t.elapsed().as_secs_f32();
        println!("{:12} {:>7} tris  {:5.2}s  {}", s.id, m.triangles.len(), secs, an.verdict.label());
        sample_reports.push(SampleReport {
            id: s.id.into(),
            name: s.name.into(),
            tests: s.tests.into(),
            triangles: m.triangles.len(),
            verdict: an.verdict.label().into(),
            findings: an.findings.iter().map(|f| format!("{:?}: {}", f.severity, f.text)).collect(),
            best_axis: an.best_axis.dir.to_array(),
            undercut_pct: an.best_axis.undercut_frac * 100.0,
            analysis_seconds: secs,
        });
        models.push((s, an));
    }

    // 2. molds, in parallel
    let jobs: Vec<(usize, MoldKind)> = (0..models.len()).flat_map(|i| kinds.iter().map(move |k| (i, *k))).collect();
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, MoldKind, Result<MoldResult>, f32)>> = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..threads.max(1) {
            sc.spawn(|| loop {
                let j = next.fetch_add(1, Ordering::SeqCst);
                let Some(&(i, kind)) = jobs.get(j) else { break };
                let mat = presets.material(default_material(kind)).unwrap();
                let t = Instant::now();
                let r = build_one(&be, &models[i].1, kind, mat, pr);
                let secs = t.elapsed().as_secs_f32();
                println!(
                    "  {:12} {:10} {:6.1}s  {}",
                    models[i].0.id,
                    kind.id(),
                    secs,
                    match &r {
                        Ok(_) => "ok".to_string(),
                        Err(e) => format!("ERROR {e}"),
                    }
                );
                done.lock().unwrap().push((i, kind, r, secs));
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(i, k, ..)| (*i, MoldKind::ALL.iter().position(|x| x == k)));

    // 3. reports and pictures
    let h = if a.opts.contains_key("no-png") { None } else { Some(Headless::new()?) };
    if let Some(h) = &h {
        println!("rendering on {}", h.adapter_name);
        for (s, an) in &models {
            let dir = root.join(s.id);
            std::fs::create_dir_all(&dir)?;
            h.render_framed(&views::analysis_scene(an), cam(-0.95, 0.35), size, BG)?.save(dir.join("analysis.png"))?;
            if an.cavities > 0 {
                // cut it open to show the sealed cavity
                let (_, lower) = be.split(&an.mesh, Plane { normal: Vec3::Y, offset: an.mesh.aabb().unwrap().center().y })?;
                let mut sc = Scene::new();
                sc.add(&lower, Mat4::IDENTITY, views::C_UNDERCUT);
                h.render_framed(&sc, cam(1.2, 0.35), size, BG)?.save(dir.join("cutaway.png"))?;
            }
        }
    }
    let mut reports = Vec::new();
    // advice needs the analysis run with each material's feature size and draft
    let mut by_mat: BTreeMap<(usize, String), Analysis> = BTreeMap::new();
    for (i, kind, r, secs) in &done {
        let (s, _) = &models[*i];
        let mat = presets.material(default_material(*kind)).unwrap();
        let dir = root.join(s.id).join(kind.id());
        let rep = match r {
            Ok(r) => {
                write_parts(r, &dir)?;
                if let Some(h) = &h {
                    render_mold(h, r, &dir, size)?;
                }
                let (parts, problems) = check_parts(r, pr);
                let (cast_g, silicone_g) = r.amounts(mat);
                let an_m = by_mat.entry((*i, mat.id.clone())).or_insert_with(|| {
                    analyze(&models[*i].1.mesh, &CheckSettings { min_feature: mat.min_feature_mm, min_draft_deg: mat.min_draft_deg, ..Default::default() })
                });
                let adv = advise(an_m, *kind, mat, pr, pm);
                MoldReport {
                    sample: s.id.into(),
                    kind: kind.id().into(),
                    material: mat.id.clone(),
                    printer: pr.id.clone(),
                    ok: problems.is_empty(),
                    error: None,
                    seconds: *secs,
                    cast_g,
                    silicone_g,
                    parts,
                    print_material: pm.id().into(),
                    advice: adv,
                    notes: r.notes.clone(),
                    warnings: r.warnings.clone(),
                    problems,
                }
            }
            Err(e) => MoldReport {
                sample: s.id.into(),
                kind: kind.id().into(),
                material: mat.id.clone(),
                printer: pr.id.clone(),
                ok: false,
                error: Some(e.to_string()),
                seconds: *secs,
                cast_g: 0.0,
                silicone_g: 0.0,
                parts: vec![],
                print_material: pm.id().into(),
                advice: vec![],
                notes: vec![],
                warnings: vec![],
                problems: vec![],
            },
        };
        if !rep.problems.is_empty() {
            println!("  PROBLEMS {} {}: {}", s.id, kind.id(), rep.problems.join("; "));
        }
        reports.push(rep);
    }
    #[derive(Serialize)]
    struct All<'a> {
        printer: &'a str,
        samples: Vec<SampleReport>,
        molds: Vec<MoldReport>,
    }
    std::fs::write(
        root.join("report.json"),
        serde_json::to_string_pretty(&All { printer: &pr.id, samples: sample_reports, molds: reports })?,
    )?;
    Ok(())
}


/// Which mold types work for a model with each material.
fn advise_cmd(a: &Args, presets: &Presets) -> Result<()> {
    let path = a.pos.first().ok_or_else(|| anyhow!("mold advise MODEL.stl [--material M] [--all]"))?;
    let pr = printer(presets, a.opts.get("printer").map(String::as_str).unwrap_or("bambu_x1"))?;
    let pm = print_mat(a, pr)?;
    let m = io::load_stl(path)?;
    let mats: Vec<&Material> = if a.opts.contains_key("all") {
        presets.materials.iter().collect()
    } else {
        vec![material(presets, a.opts.get("material").map(String::as_str).unwrap_or("epoxy"))?]
    };
    let mut md = format!(
        "# Mold types for {}\n\nPrinter: {} ({})\n\n| Material | Best mold type | Also works | Watch out |\n|---|---|---|---|\n",
        Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or(path),
        pr.name,
        pm.label()
    );
    for mat in mats {
        let an = analyze(&m, &CheckSettings { min_feature: mat.min_feature_mm, min_draft_deg: mat.min_draft_deg, ..Default::default() });
        let rank = rank_kinds(&an, mat, pr, pm);
        let works: Vec<_> = rank.iter().filter(|c| c.works).collect();
        let best = works.first();
        let also: Vec<&str> = works.iter().skip(1).take(2).map(|c| c.kind.id()).collect();
        let watch = match best {
            Some(b) => b.reason.clone().unwrap_or_default(),
            None => rank.first().and_then(|c| c.reason.clone()).unwrap_or_default(),
        };
        println!(
            "{:18} {:10} {:24} {}",
            mat.id,
            best.map(|b| b.kind.id()).unwrap_or("none"),
            also.join(","),
            watch
        );
        md += &format!(
            "| {} | {} | {} | {} |\n",
            mat.name,
            best.map(|b| b.kind.label()).unwrap_or("None: printed molds can't take it"),
            also.join(", "),
            watch.replace('|', "/")
        );
        if !a.opts.contains_key("all") {
            if let Some(b) = best {
                for f in advise(&an, b.kind, mat, pr, pm) {
                    println!("  {:?}: {}", f.severity, f.text);
                }
            }
        }
    }
    if let Some(f) = a.opts.get("md") {
        std::fs::write(f, md)?;
    }
    Ok(())
}
