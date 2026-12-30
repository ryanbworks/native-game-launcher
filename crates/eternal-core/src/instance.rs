//! An installation: a Minecraft version with its own worlds, mods and settings.

use crate::boost::Boost;
use crate::paths::Paths;
use crate::platform;
use crate::versions::{Loader, LoaderKind};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The group's modpack: always the same version, kept in step with the server.
pub const REALMS_ID: &str = "eternal-realms";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// The Minecraft version.
    pub version: String,
    pub loader: Option<Loader>,
    #[serde(default)]
    pub boost: Option<Boost>,
    /// Horizon, the game rewritten in Rust, instead of the one from Mojang.
    #[serde(default)]
    pub horizon: bool,
    /// The picture shown on the shelf.
    #[serde(default)]
    pub cover: String,
    /// Megabytes; nothing means the launcher decides.
    #[serde(default)]
    pub memory: Option<u32>,
    /// Nothing means as in the launcher's settings.
    #[serde(default)]
    pub fullscreen: Option<bool>,
    /// For Java, after the ones of the launcher's settings.
    #[serde(default)]
    pub java_arguments: String,
    /// Seconds since 1970.
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub file: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub folder: String,
    pub played: u64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn modified(path: &Path) -> u64 {
    path.metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_secs())
}

/// A folder name that is valid on every system: lowercase letters, digits and dashes.
fn slug(name: &str) -> String {
    let mut text = String::new();
    for character in name.to_lowercase().chars() {
        let plain = match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if plain.is_ascii_alphanumeric() {
            text.push(plain);
        } else if !text.is_empty() && !text.ends_with('-') {
            text.push('-');
        }
    }
    let text: String = text.trim_end_matches('-').chars().take(40).collect();
    // Windows keeps some names for devices; a prefix makes any of them usable.
    let numbered = text.len() == 4 && (text.starts_with("com") || text.starts_with("lpt"));
    if text.is_empty() || ["con", "prn", "aux", "nul"].contains(&text.as_str()) || numbered {
        return format!("jogo-{text}").trim_end_matches('-').to_owned();
    }
    text
}

/// The name without spaces around it, when it can be used. The folder keeps the first one.
pub fn valid_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        bail!("Dê um nome de até 40 letras para a instalação.");
    }
    Ok(name)
}

impl Instance {
    pub fn realms() -> Self {
        Self {
            id: REALMS_ID.to_owned(),
            name: "Eternal Realms".to_owned(),
            version: "1.20.1".to_owned(),
            loader: Some(Loader { kind: LoaderKind::Forge, version: Some("47.4.10".to_owned()) }),
            boost: None,
            horizon: false,
            cover: String::new(),
            memory: None,
            fullscreen: None,
            java_arguments: String::new(),
            created: 0,
            last_played: None,
        }
    }

    pub fn create(paths: &Paths, name: &str, version: &str, loader: Option<Loader>, boost: Option<Boost>, cover: &str) -> Result<Self> {
        let name = valid_name(name)?;
        std::fs::create_dir_all(paths.instances())?;
        let base = slug(name);
        // Creating the folder is what reserves the name.
        let id = (1..1000)
            .map(|count| if count == 1 { base.clone() } else { format!("{base}-{count}") })
            .find(|id| id != REALMS_ID && std::fs::create_dir(paths.instances().join(id)).is_ok())
            .context("Não deu para criar a pasta da instalação.")?;
        let instance = Self {
            id,
            name: name.to_owned(),
            version: version.to_owned(),
            loader,
            boost,
            horizon: false,
            cover: cover.to_owned(),
            memory: None,
            fullscreen: None,
            java_arguments: String::new(),
            created: now(),
            last_played: None,
        };
        instance.save(paths)?;
        log::info!(target: "launcher", "Instalação criada: {instance:?}");
        Ok(instance)
    }

    pub fn create_horizon(paths: &Paths, name: &str, cover: &str) -> Result<Self> {
        let instance = Self { horizon: true, ..Self::create(paths, name, crate::horizon::MINECRAFT, None, None, cover)? };
        instance.save(paths)?;
        Ok(instance)
    }

    fn folder(&self, paths: &Paths) -> PathBuf {
        paths.instances().join(&self.id)
    }

    /// The folder the game sees as its own.
    pub fn game_dir(&self, paths: &Paths) -> PathBuf {
        if self.id == REALMS_ID { paths.realms_game() } else { self.folder(paths).join("minecraft") }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        platform::write_atomic(&self.folder(paths).join("instance.json"), &serde_json::to_vec_pretty(self)?)
    }

    /// Every installation, the last one played first. A folder that cannot be read is skipped.
    pub fn list(paths: &Paths) -> Vec<Self> {
        let mut list: Vec<Self> = std::fs::read_dir(paths.instances())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let id = entry.file_name().into_string().ok().filter(|id| id != REALMS_ID)?;
                let bytes = std::fs::read(entry.path().join("instance.json")).ok()?;
                Some(Self { id, ..serde_json::from_slice(&bytes).ok()? })
            })
            .collect();
        list.sort_by_key(|instance| std::cmp::Reverse(instance.last_played.unwrap_or(0).max(instance.created)));
        list
    }

    /// Moves the installation, worlds included, to the launcher's own trash folder. Nothing
    /// is erased: the player can bring it back or delete it for good.
    pub fn discard(&self, paths: &Paths) -> Result<PathBuf> {
        let trash = paths.trash();
        std::fs::create_dir_all(&trash)?;
        let target = trash.join(format!("{}-{}", self.id, now()));
        std::fs::rename(self.folder(paths), &target).context("Feche o jogo antes de remover a instalação.")?;
        log::info!(target: "launcher", "Instalação {} foi para {}", self.name, target.display());
        Ok(target)
    }

    pub fn mods(&self, paths: &Paths) -> Vec<Mod> {
        let mut mods: Vec<_> = std::fs::read_dir(self.game_dir(paths).join("mods"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let file = name.strip_suffix(".disabled").unwrap_or(&name);
                file.to_lowercase().ends_with(".jar").then(|| Mod { file: file.to_owned(), enabled: file == name })
            })
            .collect();
        mods.sort_by_key(|entry| entry.file.to_lowercase());
        mods
    }

    fn mod_file(&self, paths: &Paths, entry: &Mod) -> PathBuf {
        let suffix = if entry.enabled { "" } else { ".disabled" };
        self.game_dir(paths).join("mods").join(format!("{}{suffix}", entry.file))
    }

    pub fn toggle_mod(&self, paths: &Paths, entry: &Mod) -> Result<()> {
        let other = Mod { enabled: !entry.enabled, ..entry.clone() };
        log::info!(target: "mods", "{} em {}: {}", entry.file, self.name, if other.enabled { "ligado" } else { "desligado" });
        std::fs::rename(self.mod_file(paths, entry), self.mod_file(paths, &other)).context("Feche o jogo antes de mudar os mods.")
    }

    pub fn remove_mod(&self, paths: &Paths, entry: &Mod) -> Result<()> {
        log::info!(target: "mods", "{} removido de {}", entry.file, self.name);
        platform::recycle(&self.mod_file(paths, entry))
    }

    /// Copies a mod from anywhere in the computer. Returns its name.
    pub fn add_mod(&self, paths: &Paths, file: &Path) -> Result<String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !name.to_lowercase().ends_with(".jar") || zip::ZipArchive::new(std::fs::File::open(file)?).is_err() {
            bail!("{name} não é um mod. Escolha um arquivo .jar.");
        }
        if self.mods(paths).iter().any(|entry| entry.file.eq_ignore_ascii_case(&name)) {
            bail!("{name} já está na pasta de mods.");
        }
        let folder = self.game_dir(paths).join("mods");
        std::fs::create_dir_all(&folder)?;
        // Under another name until it is whole, so the game never finds half of it.
        let partial = folder.join(format!("{name}.part"));
        std::fs::copy(file, &partial).and_then(|_| std::fs::rename(&partial, folder.join(&name))).context("Não deu para copiar o mod.")?;
        log::info!(target: "mods", "{name} colocado em {}", self.name);
        Ok(name)
    }

    pub fn worlds(&self, paths: &Paths) -> Vec<World> {
        let mut worlds: Vec<_> = std::fs::read_dir(self.game_dir(paths).join("saves"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let level = entry.path().join("level.dat");
                level.is_file().then(|| Some(World { folder: entry.file_name().into_string().ok()?, played: modified(&level) }))?
            })
            .collect();
        worlds.sort_by_key(|world| std::cmp::Reverse(world.played));
        worlds
    }

    pub fn description(&self) -> String {
        if self.horizon {
            return "Horizon em Rust".to_owned();
        }
        let boost = self.boost.as_ref().map(Boost::name);
        match (self.loader.as_ref().map(|loader| loader.kind.name()), boost) {
            (Some(loader), Some(boost)) => format!("{loader} com {boost}"),
            (Some(name), None) | (None, Some(name)) => name.to_owned(),
            (None, None) => "Sem mods".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn folder_names_work_everywhere() {
        assert_eq!(slug("Sobrevivência 2!"), "sobrevivencia-2");
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("CON"), "jogo-con");
        assert_eq!(slug("Com1"), "jogo-com1");
        assert_eq!(slug("Combate"), "combate");
        assert_eq!(slug("日本"), "jogo");
    }

    #[test]
    fn same_name_gets_its_own_folder() {
        let paths = scratch("instances");
        let one = Instance::create(&paths, "Fábrica", "1.21.1", None, None, "nether").unwrap();
        let two = Instance::create(&paths, "Fábrica", "1.8.9", None, None, "ilhas").unwrap();
        assert_eq!((one.id.as_str(), two.id.as_str()), ("fabrica", "fabrica-2"));
        assert_eq!(Instance::list(&paths).len(), 2);
        assert!(Instance::create(&paths, "  ", "1.8.9", None, None, "").is_err());

        let game = one.game_dir(&paths);
        std::fs::create_dir_all(game.join("saves/Vila")).unwrap();
        std::fs::write(game.join("saves/Vila/level.dat"), "x").unwrap();
        assert_eq!(one.worlds(&paths)[0].folder, "Vila");
        let kept = one.discard(&paths).unwrap();
        assert!(kept.join("minecraft/saves/Vila/level.dat").is_file());
        assert_eq!(Instance::list(&paths), [two]);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn mods_turn_off_without_being_deleted() {
        let paths = scratch("mods");
        let instance = Instance::create(&paths, "Mods", "1.21.1", None, None, "").unwrap();
        let folder = instance.game_dir(&paths).join("mods");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("sodium.jar"), "x").unwrap();
        std::fs::write(folder.join("leia.txt"), "x").unwrap();
        let entry = instance.mods(&paths).remove(0);
        instance.toggle_mod(&paths, &entry).unwrap();
        assert!(folder.join("sodium.jar.disabled").is_file());
        assert_eq!(instance.mods(&paths), [Mod { file: "sodium.jar".into(), enabled: false }]);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
