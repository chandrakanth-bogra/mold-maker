//! Material and printer presets, loaded from TOML (built-in copies are
//! compiled in; a user file with the same shape can replace them).

use serde::{Deserialize, Serialize};

use crate::{MoldError, Result};

pub const BUILTIN_MATERIALS: &str = include_str!("../../../presets/materials.toml");
pub const BUILTIN_PRINTERS: &str = include_str!("../../../presets/printers.toml");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    pub id: String,
    pub name: String,
    pub family: String,
    /// Mold kinds that suit this material, best first.
    pub mold: Vec<String>,
    /// Can be poured straight into a printed mold.
    pub direct_print: bool,
    pub shrink_pct: f32,
    pub min_draft_deg: f32,
    pub min_wall_mm: f32,
    pub min_feature_mm: f32,
    pub pour_temp_c: f32,
    pub sprue_d_mm: f32,
    pub vent_d_mm: f32,
    pub silicone_mm: f32,
    /// g/cm3 of the poured material.
    pub density: f32,
    #[serde(default)]
    pub blocked_print: Vec<String>,
    #[serde(default)]
    pub food_safe: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tech {
    Fdm,
    Resin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Printer {
    pub id: String,
    pub name: String,
    pub tech: Tech,
    pub bed: [f32; 3],
    pub clearance_mm: f32,
    pub min_wall_mm: f32,
    pub layer_mm: f32,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct MaterialFile {
    material: Vec<Material>,
}

#[derive(Deserialize)]
struct PrinterFile {
    printer: Vec<Printer>,
}

#[derive(Debug, Clone)]
pub struct Presets {
    pub materials: Vec<Material>,
    pub printers: Vec<Printer>,
}

impl Presets {
    pub fn builtin() -> Presets {
        Presets::parse(BUILTIN_MATERIALS, BUILTIN_PRINTERS).expect("built-in presets parse")
    }

    pub fn parse(materials: &str, printers: &str) -> Result<Presets> {
        let m: MaterialFile = toml::from_str(materials).map_err(|e| MoldError::Preset(e.to_string()))?;
        let p: PrinterFile = toml::from_str(printers).map_err(|e| MoldError::Preset(e.to_string()))?;
        Ok(Presets { materials: m.material, printers: p.printer })
    }

    pub fn material(&self, id: &str) -> Option<&Material> {
        self.materials.iter().find(|m| m.id == id)
    }

    pub fn printer(&self, id: &str) -> Option<&Printer> {
        self.printers.iter().find(|p| p.id == id)
    }
}

/// Silicone used to make pour-box and mother molds (g/cm3).
pub const SILICONE_DENSITY: f32 = 1.1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_load() {
        let p = Presets::builtin();
        assert!(p.materials.len() >= 25, "{}", p.materials.len());
        assert!(p.printers.iter().any(|p| p.tech == Tech::Resin));
        assert!(p.material("epoxy").is_some());
    }
}
