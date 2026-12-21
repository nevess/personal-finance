//! Import formats bundled with the app, one per bank export.

use crate::ImportFormat;

pub struct Preset {
    pub id: &'static str,
    toml: &'static str,
}

impl Preset {
    pub fn format(&self) -> ImportFormat {
        // Validity of every bundled preset is checked by the tests below.
        ImportFormat::from_toml(self.toml).expect("bundled preset is valid")
    }

    pub fn description(&self) -> String {
        self.format().name.unwrap_or_default()
    }
}

const PRESETS: &[Preset] = &[
    Preset { id: "novobanco", toml: include_str!("../presets/novobanco.toml") },
    Preset { id: "bancobest", toml: include_str!("../presets/bancobest.toml") },
];

pub fn all() -> &'static [Preset] {
    PRESETS
}

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id.eq_ignore_ascii_case(id.trim()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_preset_is_valid() {
        for preset in super::all() {
            assert!(!preset.description().is_empty(), "{} needs a name", preset.id);
        }
    }
}
