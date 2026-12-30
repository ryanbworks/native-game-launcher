//! What makes an installation run faster: OptiFine, or the open mods that took its place.

use crate::instance::Instance;
use crate::modrinth;
use crate::optifine;
use crate::paths::Paths;
use crate::task::Task;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoostKind {
    OptiFine,
    /// Sodium, Lithium, Iris and the others, picked for the game and the loader.
    Mods,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Boost {
    pub kind: BoostKind,
    /// The OptiFine file, which stays with the installation like the loader's version; for the
    /// mods, the name of the main one.
    #[serde(default)]
    pub build: Option<String>,
    /// What went into the mods folder, so that changing one's mind takes only that away.
    /// Not empty means it is done: a mod the player removed later does not come back.
    #[serde(default)]
    pub files: Vec<String>,
}

impl Boost {
    pub fn optifine(build: &str) -> Self {
        Self { kind: BoostKind::OptiFine, build: Some(build.to_owned()), files: Vec::new() }
    }
    pub fn mods(name: &str) -> Self {
        Self { kind: BoostKind::Mods, build: Some(name.to_owned()), files: Vec::new() }
    }
    pub fn name(&self) -> &str {
        match (self.kind, &self.build) {
            (BoostKind::Mods, Some(name)) => name,
            (BoostKind::Mods, None) => "Sodium",
            (BoostKind::OptiFine, _) => "OptiFine",
        }
    }
}

/// Exchanges the boost: what the previous one installed goes away and the new one arrives
/// the next time the game is opened.
pub fn change(paths: &Paths, instance: &mut Instance, boost: Option<Boost>) -> Result<()> {
    let mods = instance.game_dir(paths).join("mods");
    for file in instance.boost.iter().flat_map(|boost| &boost.files) {
        for name in [file.clone(), format!("{file}.disabled")] {
            let file = crate::paths::join_safe(&mods, &name)?;
            if file.is_file() {
                std::fs::remove_file(file).context("Feche o jogo antes de trocar a otimização.")?;
            }
        }
    }
    instance.boost = boost;
    instance.save(paths)
}

/// Puts into the mods folder what the boost needs there. OptiFine without a loader is not a
/// mod and is handled with the game's own files.
pub fn install(paths: &Paths, instance: &mut Instance, repair: bool, task: &Task) -> Result<()> {
    let Some(boost) = instance.boost.clone().filter(|boost| boost.files.is_empty() || repair) else { return Ok(()) };
    if instance.loader.is_none() {
        return Ok(());
    }
    let mods = instance.game_dir(paths).join("mods");
    let files = match (boost.kind, &boost.build) {
        (BoostKind::OptiFine, Some(build)) => {
            let source = optifine::jar(paths, build, repair, task)?;
            std::fs::create_dir_all(&mods)?;
            if !mods.join(format!("{build}.disabled")).is_file() {
                std::fs::copy(source, mods.join(build)).context("Não deu para colocar o OptiFine na pasta de mods.")?;
            }
            vec![build.clone()]
        }
        (BoostKind::OptiFine, None) => return Ok(()),
        (BoostKind::Mods, _) => modrinth::install_boost(paths, instance, task)?,
    };
    if let Some(boost) = &mut instance.boost {
        boost.files = files;
    }
    instance.save(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn changing_it_only_takes_its_own_files() {
        let paths = scratch("boost");
        let mut instance = Instance::create(&paths, "Rápido", "1.8.9", None, None, "").unwrap();
        let mods = instance.game_dir(&paths).join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for name in ["sodium.jar", "iris.jar.disabled", "mapa.jar"] {
            std::fs::write(mods.join(name), "x").unwrap();
        }
        instance.boost = Some(Boost { files: vec!["sodium.jar".into(), "iris.jar".into(), "ausente.jar".into()], ..Boost::mods("Sodium") });
        change(&paths, &mut instance, Some(Boost::optifine("OptiFine_1.8.9_HD_U_M5.jar"))).unwrap();
        let left: Vec<_> = instance.mods(&paths).into_iter().map(|entry| entry.file).collect();
        assert_eq!(left, ["mapa.jar"]);
        assert_eq!(Instance::list(&paths)[0].boost, instance.boost);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
