//! Material and printer advice: what the chosen cast material, mold type and
//! print material mean for this model, and which mold types suit it best.

use serde::Serialize;

use crate::analysis::{Analysis, Finding, Severity};
use crate::mold::MoldKind;
use crate::presets::{Material, Printer, Tech};

/// What the mold itself is printed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum PrintMat {
    Pla,
    Petg,
    Abs,
    Pc,
    Resin,
    HighTempResin,
}

impl PrintMat {
    pub const ALL: [PrintMat; 6] =
        [PrintMat::Pla, PrintMat::Petg, PrintMat::Abs, PrintMat::Pc, PrintMat::Resin, PrintMat::HighTempResin];

    pub fn id(self) -> &'static str {
        match self {
            PrintMat::Pla => "pla",
            PrintMat::Petg => "petg",
            PrintMat::Abs => "abs",
            PrintMat::Pc => "pc",
            PrintMat::Resin => "resin",
            PrintMat::HighTempResin => "hightemp_resin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PrintMat::Pla => "PLA",
            PrintMat::Petg => "PETG",
            PrintMat::Abs => "ABS or ASA",
            PrintMat::Pc => "PC",
            PrintMat::Resin => "standard resin",
            PrintMat::HighTempResin => "high-temp resin",
        }
    }

    pub fn from_id(s: &str) -> Option<PrintMat> {
        let s = s.to_ascii_lowercase();
        PrintMat::ALL.into_iter().find(|p| p.id() == s || (s == "asa" && *p == PrintMat::Abs))
    }

    pub fn tech(self) -> Tech {
        match self {
            PrintMat::Resin | PrintMat::HighTempResin => Tech::Resin,
            _ => Tech::Fdm,
        }
    }

    /// The usual print material for a printer type.
    pub fn default_for(tech: Tech) -> PrintMat {
        match tech {
            Tech::Fdm => PrintMat::Pla,
            Tech::Resin => PrintMat::Resin,
        }
    }

    /// Rough temperature where a print starts to sag (heat deflection), deg C.
    pub fn softens_c(self) -> f32 {
        match self {
            PrintMat::Pla => 55.0,
            PrintMat::Petg => 70.0,
            PrintMat::Abs => 95.0,
            PrintMat::Pc => 115.0,
            PrintMat::Resin => 50.0,
            PrintMat::HighTempResin => 200.0,
        }
    }

    /// The name the material presets use in `blocked_print`.
    fn preset_name(self) -> &'static str {
        match self {
            PrintMat::Pla => "PLA",
            PrintMat::Petg => "PETG",
            PrintMat::Abs => "ABS",
            PrintMat::Pc => "PC",
            PrintMat::Resin | PrintMat::HighTempResin => "resin",
        }
    }
}

/// Silicone (the glove or pour-box mold) handles casts up to about this hot.
pub const SILICONE_MAX_C: f32 = 340.0;
/// Above this, ordinary silicone needs a high-temperature grade.
pub const SILICONE_HOT_C: f32 = 120.0;

/// Mold types where the cast touches the printed plastic.
pub fn cast_touches_print(kind: MoldKind) -> bool {
    !matches!(kind, MoldKind::PourBox | MoldKind::Mother)
}

/// Casts that bend enough to come out past small undercuts.
pub fn flexible_cast(mat: &Material) -> bool {
    matches!(
        mat.id.as_str(),
        "silicone_tin" | "silicone_platinum" | "latex" | "alginate" | "pu_foam" | "gelatin"
    )
}

fn f(severity: Severity, text: impl Into<String>) -> Finding {
    Finding { severity, text: text.into() }
}

fn kinds_list(ids: &[String]) -> String {
    let names: Vec<&str> =
        ids.iter().filter_map(|i| MoldKind::from_id(i)).map(|k| k.label()).collect();
    names.join(", ")
}

/// Advice for one mold type, material, printer and print material. Run
/// `analyze` with the material's `min_feature_mm` and `min_draft_deg` first.
/// `Block` severity means this combination will not work.
pub fn advise(an: &Analysis, kind: MoldKind, mat: &Material, printer: &Printer, pm: PrintMat) -> Vec<Finding> {
    let mut out = Vec::new();
    let touches = cast_touches_print(kind);

    if pm.tech() != printer.tech {
        out.push(f(
            Severity::Block,
            format!("{} can't be printed on {}", pm.label(), printer.name),
        ));
    }

    // Heat: no printed or silicone mold survives a foundry pour.
    if mat.pour_temp_c > SILICONE_MAX_C {
        out.push(f(
            Severity::Block,
            format!(
                "{} pours at about {:.0} °C, hotter than any printed or silicone mold can take",
                mat.name, mat.pour_temp_c
            ),
        ));
    } else if touches {
        if !mat.direct_print {
            out.push(f(
                Severity::Block,
                format!(
                    "{} isn't poured straight into a printed mold. Use the silicone pour box or the mother mold and cast into the silicone",
                    mat.name
                ),
            ));
        } else if mat.blocked_print.iter().any(|b| b.eq_ignore_ascii_case(pm.preset_name())) {
            out.push(f(
                Severity::Block,
                format!("{} attacks or sticks to {} prints. Print in another material or use a silicone mold", mat.name, pm.label()),
            ));
        }
        if mat.pour_temp_c > pm.softens_c() - 5.0 {
            out.push(f(
                Severity::Block,
                format!(
                    "{} pours at about {:.0} °C and {} starts to soften near {:.0} °C",
                    mat.name,
                    mat.pour_temp_c,
                    pm.label(),
                    pm.softens_c()
                ),
            ));
        } else if mat.pour_temp_c > pm.softens_c() - 15.0 {
            out.push(f(
                Severity::Warn,
                format!(
                    "{} pours at about {:.0} °C, close to where {} softens. Keep pours small or print in a hotter material",
                    mat.name,
                    mat.pour_temp_c,
                    pm.label()
                ),
            ));
        }
    } else if mat.pour_temp_c > SILICONE_HOT_C {
        out.push(f(
            Severity::Warn,
            format!(
                "{} pours at about {:.0} °C: use a high-temperature silicone rated above that for the mold",
                mat.name, mat.pour_temp_c
            ),
        ));
    }

    // Food.
    if mat.food_safe {
        if touches {
            out.push(f(
                Severity::Block,
                "Printed plastic isn't food safe: food sits in the layer lines. Make a food-grade platinum silicone mold with the pour box",
            ));
        } else {
            out.push(f(Severity::Info, "Use food-grade platinum silicone for the mold"));
        }
    }

    // Platinum silicone and resin prints.
    let silicone_on_print = !touches || mat.id == "silicone_platinum";
    if silicone_on_print && printer.tech == Tech::Resin {
        out.push(f(
            Severity::Info,
            "Platinum silicone often won't cure against resin prints. Wash and fully post-cure the prints, seal them with clear coat, or use tin-cure silicone",
        ));
    }

    // Release and finish where the cast touches the print.
    if touches && mat.pour_temp_c <= SILICONE_MAX_C && mat.direct_print {
        match mat.family.as_str() {
            "Resins and foams" => out.push(f(
                Severity::Info,
                "Seal the mold faces and use a mold release: these resins bond to bare prints",
            )),
            "Plaster, stone and ceramics" => {
                out.push(f(Severity::Info, "Brush on a soap or wax release before each pour"))
            }
            _ => {}
        }
        if printer.tech == Tech::Fdm {
            out.push(f(
                Severity::Info,
                "The cast copies the print's layer lines. Sand or coat the mold faces for a smooth finish",
            ));
        }
    }

    if kind == MoldKind::OpenFace {
        let (flat, trapped) = crate::mold::kinds::open_face_fit(&an.mesh);
        if flat < 0.03 {
            out.push(f(Severity::Warn, "The model has no flat side to leave open, so an open-face mold buries most of it"));
        } else if trapped > 0.01 && !flexible_cast(mat) {
            out.push(f(
                Severity::Warn,
                format!("About {:.0}% of the surface overhangs and locks a rigid cast in an open mold", trapped * 100.0),
            ));
        }
    }

    // Is this mold type one this material is normally made with?
    if !mat.mold.iter().any(|m| m == kind.id()) && !mat.mold.is_empty() {
        out.push(f(
            Severity::Info,
            format!("For {}, the usual mold types are: {}", mat.name, kinds_list(&mat.mold)),
        ));
    }

    // Shape against material.
    // `an` should come from `analyze` run with this material's min_feature_mm
    if an.thin_frac > 0.002 {
        out.push(f(
            Severity::Warn,
            format!(
                "About {:.1}% of the surface is thinner than the {:.1} mm that {} fills and holds reliably (thinnest about {:.2} mm)",
                an.thin_frac * 100.0,
                mat.min_feature_mm,
                mat.name,
                an.min_thickness
            ),
        ));
    }
    let rigid_mold = touches;
    if rigid_mold && !flexible_cast(mat) {
        if an.best_axis.undercut_frac > 0.005 && !matches!(kind, MoldKind::MultiPart) {
            out.push(f(
                Severity::Warn,
                format!(
                    "About {:.0}% of the surface is undercut, so a rigid cast will lock in a rigid mold. The mother mold or pour box frees it",
                    an.best_axis.undercut_frac * 100.0
                ),
            ));
        }
        if an.best_axis.low_draft_frac > 0.10 {
            out.push(f(
                Severity::Warn,
                format!(
                    "About {:.0}% of the surface has under {:.0}° of draft and may stick. Use plenty of release, or a silicone glove",
                    an.best_axis.low_draft_frac * 100.0,
                    mat.min_draft_deg
                ),
            ));
        }
    }

    if printer.tech == Tech::Resin && touches && mat.pour_temp_c > 40.0 && pm == PrintMat::Resin {
        out.push(f(Severity::Info, "Standard resin gets brittle with repeated hot pours; high-temp resin lasts longer"));
    }

    for n in &mat.notes {
        out.push(f(Severity::Info, n.clone()));
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct KindChoice {
    pub kind: MoldKind,
    /// true when nothing blocks this mold type
    pub works: bool,
    pub warnings: usize,
    /// the first thing that blocks it, or the first warning
    pub reason: Option<String>,
}

/// Every mold type for this model and material, best first.
pub fn rank_kinds(an: &Analysis, mat: &Material, printer: &Printer, pm: PrintMat) -> Vec<KindChoice> {
    let mut v: Vec<(f32, KindChoice)> = MoldKind::ALL
        .into_iter()
        .map(|kind| {
            let adv = advise(an, kind, mat, printer, pm);
            let blocks: Vec<&Finding> = adv.iter().filter(|a| a.severity == Severity::Block).collect();
            let warns: Vec<&Finding> = adv.iter().filter(|a| a.severity == Severity::Warn).collect();
            let pref = mat.mold.iter().position(|m| m == kind.id()).map(|i| i as f32).unwrap_or(10.0);
            let mut score = pref + warns.len() as f32 * 3.0 + blocks.len() as f32 * 100.0;
            // a flat-cut block is the simplest when nothing else differs
            if kind == MoldKind::Contoured && an.best_axis.low_draft_frac < 0.02 {
                score += 0.5;
            }
            let reason = blocks.first().or(warns.first()).map(|f| f.text.clone());
            (score, KindChoice { kind, works: blocks.is_empty(), warnings: warns.len(), reason })
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, c)| c).collect()
}
