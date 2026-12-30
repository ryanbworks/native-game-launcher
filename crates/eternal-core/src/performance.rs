//! How much memory each game gets, and the Leve / Equilibrado / Máximo profiles of the modpack.

use crate::paths::Paths;
use crate::platform;
use crate::state;
use anyhow::Result;
use std::path::Path;

/// `wanted` megabytes, or as much of it as leaves 40% of the computer for the rest.
fn affordable(wanted: u32, physical: u64) -> u32 {
    let spare = if physical > 0 { (physical * 6 / 10).min(65536) as u32 } else { wanted };
    (wanted.min(spare) / 512 * 512).max(2048)
}

/// Memory for an installation of the player's own: the game alone needs less than one with
/// mods, and more than it needs only makes the pauses longer.
pub fn automatic(mods: bool, physical: u64) -> (u32, u32) {
    let maximum = affordable(if mods { 6144 } else { 4096 }, physical);
    (1024, maximum)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Light,
    Balanced,
    Maximum,
}

impl Profile {
    pub const ALL: [Self; 3] = [Self::Light, Self::Balanced, Self::Maximum];

    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "Leve",
            Self::Balanced => "Equilibrado",
            Self::Maximum => "Máximo",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Light => "leve",
            Self::Balanced => "equilibrado",
            Self::Maximum => "maximo",
        }
    }
    pub fn load(paths: &Paths) -> Option<Self> {
        let saved = state::read(paths, "performanceProfile")?;
        Self::ALL.into_iter().find(|profile| saved == profile.id())
    }
    pub fn save(self, paths: &Paths) -> Result<()> {
        state::write(paths, "performanceProfile", self.id().into())
    }

    /// Minimum and maximum memory in megabytes, leaving 40% of the computer for the rest.
    pub fn memory(self, physical: u64) -> (u32, u32) {
        let wanted = match self {
            Self::Light => 3072,
            Self::Balanced => 6144,
            Self::Maximum => 8192,
        };
        let maximum = affordable(wanted, physical);
        (maximum.min(if self == Self::Light { 1024 } else { 2048 }), maximum)
    }

    fn video_options(self, modern: bool) -> Vec<(&'static str, &'static str)> {
        let pick = |light, balanced, maximum| match self {
            Self::Light => light,
            Self::Balanced => balanced,
            Self::Maximum => maximum,
        };
        let mut options = vec![
            ("renderDistance", pick("6", "10", "16")),
            ("particles", pick("2", "1", "0")),
            ("entityShadows", pick("false", "true", "true")),
            ("mipmapLevels", pick("0", "4", "4")),
        ];
        if modern {
            options.extend([
                ("simulationDistance", pick("5", "8", "12")),
                ("graphicsMode", pick("0", "1", "1")),
                ("ao", pick("false", "true", "true")),
                ("biomeBlendRadius", pick("0", "2", "5")),
                ("renderClouds", pick("\"false\"", "\"fast\"", "\"true\"")),
                ("entityDistanceScaling", pick("0.75", "1.0", "1.25")),
            ]);
        } else {
            options.extend([
                ("fancyGraphics", pick("false", "true", "true")),
                ("ao", pick("0", "2", "2")),
                ("renderClouds", pick("false", "fast", "true")),
            ]);
        }
        options
    }

    /// Changes only this profile's lines of `options.txt`; everything else the player set
    /// stays. Nothing happens before the game created the file: each version writes its own.
    pub fn apply(self, game: &Path, modern: bool) -> Result<()> {
        let file = game.join("options.txt");
        let Ok(current) = std::fs::read_to_string(&file) else { return Ok(()) };
        let merged = merge(&current, &self.video_options(modern));
        if merged != current { platform::write_atomic(&file, merged.as_bytes()) } else { Ok(()) }
    }
}

fn merge(current: &str, values: &[(&str, &str)]) -> String {
    let mut pending: Vec<_> = values.to_vec();
    let mut text = String::new();
    for line in current.lines() {
        let key = line.split(':').next().unwrap_or_default();
        match pending.iter().position(|(name, _)| *name == key) {
            Some(index) => {
                let (key, value) = pending.swap_remove(index);
                text += &format!("{key}:{value}\n");
            }
            None => text += &format!("{line}\n"),
        }
    }
    pending.iter().fold(text, |text, (key, value)| text + &format!("{key}:{value}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_leaves_room_for_the_system() {
        assert_eq!(Profile::Maximum.memory(32768), (2048, 8192));
        assert_eq!(Profile::Maximum.memory(8192), (2048, 4608));
        assert_eq!(Profile::Light.memory(0), (1024, 3072));
        assert_eq!(Profile::Balanced.memory(2048), (2048, 2048));
        assert_eq!(automatic(false, 32768), (1024, 4096));
        assert_eq!(automatic(true, 8192), (1024, 4608));
    }

    #[test]
    fn only_the_profile_lines_change() {
        let merged = merge("lang:pt_br\nrenderDistance:32\nkey_key.jump:key.keyboard.space\n", &[("renderDistance", "6"), ("ao", "false")]);
        assert_eq!(merged, "lang:pt_br\nrenderDistance:6\nkey_key.jump:key.keyboard.space\nao:false\n");
    }
}
