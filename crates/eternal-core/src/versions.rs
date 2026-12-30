//! Every version of Minecraft and the mod loaders each one has.

use crate::boost::{Boost, BoostKind};
use crate::http;
use crate::optifine;
use crate::paths::Paths;
use crate::platform;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{HashMap, HashSet};

const MOJANG: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const FABRIC: &str = "https://meta.fabricmc.net/v2/versions/game";
const QUILT: &str = "https://meta.quiltmc.org/v3/versions/game";
const FORGE: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
/// Where Sodium exists, and Embeddium, which is the same thing for Forge.
const SODIUM: &str = "https://api.modrinth.com/v2/project/sodium/version?include_changelog=false";
const EMBEDDIUM: &str = "https://api.modrinth.com/v2/project/embeddium/version?include_changelog=false";
const NEOFORGE: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Release,
    Snapshot,
    OldBeta,
    OldAlpha,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Forge,
    NeoForge,
    Quilt,
}

impl LoaderKind {
    pub const ALL: [Self; 4] = [Self::Fabric, Self::Forge, Self::NeoForge, Self::Quilt];
    pub fn name(self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
            Self::Quilt => "Quilt",
        }
    }
    /// How Modrinth and the loaders' own files call it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
            Self::Quilt => "quilt",
        }
    }
}

/// A loader and its exact version. Fabric and Quilt take the newest one on install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    pub kind: LoaderKind,
    pub version: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Version {
    pub id: String,
    pub kind: Kind,
    /// `2026-12-17`.
    pub date: String,
    pub url: String,
    pub sha1: String,
    pub loaders: Vec<Loader>,
    pub optifine: Option<OptiFine>,
    /// The loaders that have Sodium or Embeddium here, and which of the two it is.
    pub fast_mods: Vec<(LoaderKind, &'static str)>,
}

/// The OptiFine of one game.
#[derive(Clone, Debug, PartialEq)]
pub struct OptiFine {
    pub build: String,
    /// The Forge or NeoForge it works inside of. Without one, it only runs alone.
    pub partner: Option<Loader>,
}

impl Version {
    /// What can make this game faster with that loader.
    pub fn boosts(&self, loader: Option<LoaderKind>) -> Vec<BoostKind> {
        let optifine = self
            .optifine
            .as_ref()
            .is_some_and(|optifine| loader.is_none_or(|kind| optifine.partner.as_ref().is_some_and(|partner| partner.kind == kind)));
        let mods = self.renderer(loader).is_some();
        [(BoostKind::OptiFine, optifine), (BoostKind::Mods, mods)].into_iter().filter_map(|(kind, works)| works.then_some(kind)).collect()
    }

    /// Sodium or Embeddium, whichever this game has with that loader.
    pub fn renderer(&self, loader: Option<LoaderKind>) -> Option<&'static str> {
        self.fast_mods.iter().find(|(kind, _)| Some(*kind) == loader).map(|(_, name)| *name)
    }

    /// The loader and the boost to install together. OptiFine reaches deep into Forge, so it
    /// asks for the version it was made with.
    pub fn pair(&self, loader: Option<LoaderKind>, boost: Option<BoostKind>) -> (Option<Loader>, Option<Boost>) {
        let boost = boost.filter(|boost| self.boosts(loader).contains(boost));
        let listed = || self.loaders.iter().find(|entry| Some(entry.kind) == loader).cloned();
        match (boost, &self.optifine) {
            (Some(BoostKind::OptiFine), Some(optifine)) => (loader.and(optifine.partner.clone()), Some(Boost::optifine(&optifine.build))),
            (Some(BoostKind::Mods), _) => (listed(), self.renderer(loader).map(Boost::mods)),
            _ => (listed(), None),
        }
    }
}

#[derive(Deserialize)]
struct Manifest {
    versions: Vec<ManifestEntry>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestEntry {
    id: String,
    #[serde(rename = "type")]
    kind: Kind,
    url: String,
    sha1: String,
    release_time: String,
}
#[derive(Deserialize)]
struct MetaGame {
    version: String,
}
#[derive(Deserialize)]
struct Promotions {
    promos: HashMap<String, String>,
}
#[derive(Deserialize)]
struct ModVersion {
    game_versions: Vec<String>,
    loaders: Vec<String>,
}
#[derive(Deserialize)]
struct NeoVersions {
    versions: Vec<String>,
}

fn cached<T: DeserializeOwned>(paths: &Paths, name: &str, url: &str) -> Result<T> {
    cached_as(paths, name, url, |bytes| Ok(serde_json::from_slice(bytes)?))
}

/// Asks the network and keeps a copy; without internet, the last copy answers.
fn cached_as<T>(paths: &Paths, name: &str, url: &str, parse: impl Fn(&[u8]) -> Result<T>) -> Result<T> {
    let file = paths.cache().join("lists").join(name);
    match http::get(url) {
        Ok(bytes) => {
            let value = parse(&bytes)?;
            let _ = platform::write_atomic(&file, &bytes);
            Ok(value)
        }
        Err(error) => match std::fs::read(&file) {
            Ok(bytes) => {
                log::warn!(target: "rede", "Sem {name} novo: vale a cópia guardada");
                parse(&bytes)
            }
            Err(_) => Err(error),
        },
    }
}

/// The whole list, newest first. A loader site that does not answer only hides that loader.
pub fn load(paths: &Paths) -> Result<Vec<Version>> {
    let (mojang, fabric, quilt, forge, neoforge, optifine, sodium, embeddium) = std::thread::scope(|scope| {
        let mojang = scope.spawn(|| cached::<Manifest>(paths, "minecraft.json", MOJANG));
        let fabric = scope.spawn(|| cached::<Vec<MetaGame>>(paths, "fabric.json", FABRIC));
        let quilt = scope.spawn(|| cached::<Vec<MetaGame>>(paths, "quilt.json", QUILT));
        let forge = scope.spawn(|| cached::<Promotions>(paths, "forge.json", FORGE));
        let neoforge = scope.spawn(|| cached::<NeoVersions>(paths, "neoforge.json", NEOFORGE));
        let optifine = scope.spawn(|| cached_as(paths, "optifine.html", optifine::LIST, optifine_builds));
        let sodium = scope.spawn(|| cached::<Vec<ModVersion>>(paths, "sodium.json", SODIUM));
        let embeddium = scope.spawn(|| cached::<Vec<ModVersion>>(paths, "embeddium.json", EMBEDDIUM));
        let lists = (mojang.join(), fabric.join(), quilt.join(), forge.join(), neoforge.join());
        (lists.0, lists.1, lists.2, lists.3, lists.4, optifine.join(), sodium.join(), embeddium.join())
    });
    let games = |list: std::thread::Result<Result<Vec<MetaGame>>>| -> HashSet<String> {
        list.ok().and_then(Result::ok).unwrap_or_default().into_iter().map(|game| game.version).collect()
    };
    let (fabric, quilt) = (games(fabric), games(quilt));
    let forge = forge.ok().and_then(Result::ok).map(|list| list.promos).unwrap_or_default();
    let neoforge = newest_neoforge(&neoforge.ok().and_then(Result::ok).map(|list| list.versions).unwrap_or_default());

    let optifine = optifine.ok().and_then(Result::ok).unwrap_or_default();
    let renderers =
        [("Sodium", sodium), ("Embeddium", embeddium)].map(|(name, list)| (name, list.ok().and_then(Result::ok).unwrap_or_default()));
    let mut fast_mods: HashMap<(LoaderKind, &str), &'static str> = HashMap::new();
    for (name, versions) in &renderers {
        for version in versions {
            for kind in LoaderKind::ALL {
                // Quilt runs the mods made for Fabric.
                let works = |loader: &String| loader == kind.id() || (kind == LoaderKind::Quilt && loader == LoaderKind::Fabric.id());
                if version.loaders.iter().any(works) {
                    for game in &version.game_versions {
                        fast_mods.entry((kind, game)).or_insert(name);
                    }
                }
            }
        }
    }

    let manifest = mojang.map_err(|_| anyhow::anyhow!("A lista de versões falhou."))??;
    Ok(manifest
        .versions
        .into_iter()
        .map(|entry| {
            let mut loaders = Vec::new();
            if fabric.contains(&entry.id) {
                loaders.push(Loader { kind: LoaderKind::Fabric, version: None });
            }
            if let Some(version) = forge_version(&forge, &entry.id) {
                loaders.push(Loader { kind: LoaderKind::Forge, version: Some(version) });
            }
            if let Some(version) = neoforge.get(&entry.id) {
                loaders.push(Loader { kind: LoaderKind::NeoForge, version: Some(version.clone()) });
            }
            if quilt.contains(&entry.id) {
                loaders.push(Loader { kind: LoaderKind::Quilt, version: None });
            }
            let build = optifine.iter().find(|build| build.game == entry.id);
            let optifine = build.map(|build| OptiFine { build: build.file.clone(), partner: partner(build, &forge, &neoforge) });
            let renderer = |loader: &Loader| Some((loader.kind, *fast_mods.get(&(loader.kind, entry.id.as_str()))?));
            let fast_mods = loaders.iter().filter_map(renderer).collect();
            Version {
                date: entry.release_time.chars().take(10).collect(),
                id: entry.id,
                kind: entry.kind,
                url: entry.url,
                sha1: entry.sha1,
                loaders,
                optifine,
                fast_mods,
            }
        })
        .collect())
}

/// Where the version file of one game is, with its checksum.
pub fn address(paths: &Paths, id: &str) -> Result<(String, String)> {
    let manifest: Manifest = cached(paths, "minecraft.json", MOJANG)?;
    let entry = manifest.versions.into_iter().find(|entry| entry.id == id);
    entry.map(|entry| (entry.url, entry.sha1)).with_context(|| format!("O Minecraft {id} não está na lista da Mojang."))
}

/// An empty list means the site changed: better to keep the last copy than to believe it.
fn optifine_builds(page: &[u8]) -> Result<Vec<optifine::Build>> {
    let builds = optifine::parse(&String::from_utf8_lossy(page));
    anyhow::ensure!(!builds.is_empty(), "O site do OptiFine mudou.");
    Ok(builds)
}

/// The exact loader an OptiFine build was made with. Old Forges and NeoForge are named only
/// by the build number: any later build of the same Forge serves, and NeoForge's is the end
/// of its version.
fn partner(build: &optifine::Build, forge: &HashMap<String, String>, neoforge: &HashMap<String, String>) -> Option<Loader> {
    let (kind, wanted) = build.partner.as_ref()?;
    let version = if wanted.contains('.') {
        wanted.clone()
    } else if *kind == LoaderKind::NeoForge {
        format!("{}.{wanted}", neoforge.get(&build.game)?.split('-').next()?.rsplit_once('.')?.0)
    } else {
        let number = |version: &str| version.rsplit('.').next().and_then(|number| number.parse::<u32>().ok());
        let options = ["recommended", "latest"].map(|name| forge.get(&format!("{}-{name}", build.game)));
        options.into_iter().flatten().find(|version| number(version) >= number(wanted))?.clone()
    };
    Some(Loader { kind: *kind, version: Some(version) })
}

/// The recommended Forge, else the latest. Before 1.6 Forge was pasted into the game's jar
/// by hand, with no installer to run, so it is not offered.
fn forge_version(promos: &HashMap<String, String>, game: &str) -> Option<String> {
    let minor: u32 = game.strip_prefix("1.").and_then(|rest| rest.split('.').next()).map_or(Some(99), |n| n.parse().ok())?;
    if minor < 6 {
        return None;
    }
    promos.get(&format!("{game}-recommended")).or_else(|| promos.get(&format!("{game}-latest"))).cloned()
}

/// Which game a NeoForge version is for: `21.1.90` is 1.21.1 and `26.4.1.7-beta` is 26.4.1.
fn neoforge_game(version: &str) -> Option<String> {
    let mut parts = version.split(['.', '-', '+']);
    let mut number = || parts.next()?.parse::<u32>().ok();
    let (first, second) = (number()?, number()?);
    if first >= 26 {
        let third = number()?;
        return Some(if third == 0 { format!("{first}.{second}") } else { format!("{first}.{second}.{third}") });
    }
    (first >= 20).then(|| if second == 0 { format!("1.{first}") } else { format!("1.{first}.{second}") })
}

/// The newest NeoForge of each game, a finished one whenever there is any. The list comes
/// oldest first.
fn newest_neoforge(versions: &[String]) -> HashMap<String, String> {
    let mut newest: HashMap<String, String> = HashMap::new();
    for version in versions {
        // Snapshot builds carry a "+snapshot-1" tag and belong to no release.
        let Some(game) = neoforge_game(version).filter(|_| !version.contains('+')) else { continue };
        let keep = newest.get(&game).is_some_and(|current| !current.contains('-') && version.contains('-'));
        if !keep {
            newest.insert(game, version.clone());
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neoforge_names_its_game() {
        for (version, game) in
            [("20.2.86", "1.20.2"), ("21.0.167", "1.21"), ("21.1.90", "1.21.1"), ("26.4.1.7-beta", "26.4.1"), ("26.3.0.119", "26.3")]
        {
            assert_eq!(neoforge_game(version).as_deref(), Some(game), "{version}");
        }
        assert_eq!(neoforge_game("0.25w14craftmine.3-beta"), None);
    }

    #[test]
    fn a_finished_neoforge_beats_a_later_beta() {
        let list = ["21.1.1-beta", "21.1.5", "21.1.6-beta", "26.4.1.6-beta", "26.4.1.7-beta"].map(str::to_owned);
        let newest = newest_neoforge(&list);
        assert_eq!(newest["1.21.1"], "21.1.5");
        assert_eq!(newest["26.4.1"], "26.4.1.7-beta");
    }

    #[test]
    fn optifine_brings_the_forge_it_works_with() {
        let build = |game: &str, partner: Option<(LoaderKind, &str)>| optifine::Build {
            game: game.to_owned(),
            file: "OptiFine.jar".to_owned(),
            partner: partner.map(|(kind, version)| (kind, version.to_owned())),
        };
        let list = |entries: &[(&str, &str)]| entries.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
        let forge = list(&[("1.8-recommended", "11.14.4.1563"), ("1.8-latest", "11.14.4.1577"), ("1.8.9-recommended", "11.15.1.2318")]);
        let neoforge = list(&[("26.3", "26.3.0.131-beta")]);
        let version = |build| partner(&build, &forge, &neoforge).and_then(|loader| loader.version);
        assert_eq!(version(build("1.8.9", Some((LoaderKind::Forge, "1902")))).as_deref(), Some("11.15.1.2318"));
        assert_eq!(version(build("1.8", Some((LoaderKind::Forge, "1577")))).as_deref(), Some("11.14.4.1577"));
        assert_eq!(version(build("1.21.11", Some((LoaderKind::Forge, "61.0.8")))).as_deref(), Some("61.0.8"));
        assert_eq!(version(build("26.3", Some((LoaderKind::NeoForge, "119")))).as_deref(), Some("26.3.0.119"));
        assert_eq!(version(build("26.2", None)), None);
    }

    #[test]
    fn each_loader_offers_only_what_works_with_it() {
        let loader = |kind, version: &str| Loader { kind, version: Some(version.to_owned()) };
        let version = Version {
            id: "1.20.1".to_owned(),
            kind: Kind::Release,
            date: String::new(),
            url: String::new(),
            sha1: String::new(),
            loaders: vec![loader(LoaderKind::Fabric, "0.20.1"), loader(LoaderKind::Forge, "47.4.10")],
            optifine: Some(OptiFine { build: "OptiFine.jar".to_owned(), partner: Some(loader(LoaderKind::Forge, "47.2.18")) }),
            fast_mods: vec![(LoaderKind::Fabric, "Sodium"), (LoaderKind::Forge, "Embeddium")],
        };
        assert_eq!(version.boosts(None), [BoostKind::OptiFine]);
        assert_eq!(version.boosts(Some(LoaderKind::Fabric)), [BoostKind::Mods]);
        assert_eq!(version.boosts(Some(LoaderKind::Forge)), [BoostKind::OptiFine, BoostKind::Mods]);
        let pair = |loader, boost| {
            let (loader, boost) = version.pair(loader, boost);
            (loader.and_then(|loader| loader.version), boost.map(|boost| boost.name().to_owned()))
        };
        let forge = Some(LoaderKind::Forge);
        assert_eq!(pair(forge, Some(BoostKind::OptiFine)), (Some("47.2.18".to_owned()), Some("OptiFine".to_owned())));
        assert_eq!(pair(forge, Some(BoostKind::Mods)), (Some("47.4.10".to_owned()), Some("Embeddium".to_owned())));
        assert_eq!(pair(Some(LoaderKind::Fabric), Some(BoostKind::OptiFine)), (Some("0.20.1".to_owned()), None));
    }

    #[test]
    fn forge_prefers_recommended() {
        let promos =
            [("1.20.1-latest", "47.4.13"), ("1.20.1-recommended", "47.4.10"), ("1.5.2-latest", "7.8.1.738"), ("26.4-latest", "67.0.8")]
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into();
        assert_eq!(forge_version(&promos, "1.20.1").as_deref(), Some("47.4.10"));
        assert_eq!(forge_version(&promos, "26.4").as_deref(), Some("67.0.8"));
        assert_eq!(forge_version(&promos, "1.5.2"), None);
        assert_eq!(forge_version(&promos, "b1.7.3"), None);
    }
}
