//! Brings an installation to the point where the game can start.

use crate::boost::{self, BoostKind};
use crate::download::{Download, download_all, extract};
use crate::hash::Checksum;
use crate::http;
use crate::instance::{Instance, REALMS_ID};
use crate::java;
use crate::loaders;
use crate::log_reader;
use crate::optifine;
use crate::paths::Paths;
use crate::platform;
use crate::profile::{Library, Profile};
use crate::realms;
use crate::task::Task;
use crate::versions::{self, LoaderKind};
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const ASSETS: &str = "https://resources.download.minecraft.net/";

pub struct Prepared {
    pub profile: Profile,
    pub java: PathBuf,
    pub classpath: Vec<PathBuf>,
    pub natives: PathBuf,
    /// What versions before 1.7 read instead of the shared store.
    pub legacy_assets: Option<PathBuf>,
    pub logging: Option<Logging>,
}

/// The log settings Mojang ships for the game and the argument that points at them.
#[derive(Clone, Debug)]
pub struct Logging {
    pub file: PathBuf,
    pub argument: String,
}

/// Downloads and checks everything the installation needs. With `repair`, files already in
/// place are hashed again and the loader is rebuilt. Without internet, an installation that
/// was complete once still gets ready.
pub fn prepare(paths: &Paths, instance: &mut Instance, repair: bool, task: &Task) -> Result<Prepared> {
    task.stage(format!("Conferindo o Minecraft {}", instance.version));
    log_reader::announce(instance);
    std::fs::create_dir_all(instance.game_dir(paths)).context("Não deu para criar a pasta do jogo.")?;
    let reuse = paths.reusable();
    log::debug!(target: "preparo", "{instance:?}, conferência completa: {repair}. Pastas para aproveitar arquivos: {reuse:?}");
    let game = Profile::vanilla(version_file(paths, &instance.version)?)?;
    let java = java::ensure(paths, &game, repair, task)?;
    task.stage(format!("Baixando o Minecraft {}", instance.version));
    download_all(vec![game.client(paths)?], &reuse, repair, task)?;

    let mut client = paths.version_jar(&game.id);
    let profile = match &mut instance.loader {
        None => match instance.boost.as_ref().filter(|boost| boost.kind == BoostKind::OptiFine).and_then(|boost| boost.build.as_deref()) {
            Some(build) => optifine::install(paths, &game, build, &java, repair, task).context("Não deu para instalar o OptiFine")?,
            None => game,
        },
        Some(loader) => {
            if loader.version.is_none() {
                // The version stays with the installation: updating is the player's choice.
                loader.version = loaders::newest(loader.kind, &game.id)?;
            }
            let profile = loaders::install(paths, &game, loader, &java, repair, task)?;
            if matches!(loader.kind, LoaderKind::Forge | LoaderKind::NeoForge) {
                // Forge finds the game's jar by the name of its own version and ignores it;
                // with any other name the same classes would be loaded twice.
                client = paths.version_jar(&profile.id);
                link(&paths.version_jar(&profile.game), &client)?;
            }
            if instance.id != REALMS_ID {
                instance.save(paths)?;
            }
            profile
        }
    };

    let libraries = profile.libraries(paths)?;
    let index_file = profile.asset_index(paths)?;
    let index_path = index_file.destination.clone();
    download_all(vec![index_file], &reuse, repair, task)?;
    let index: Value = serde_json::from_slice(&std::fs::read(&index_path)?).context("A lista de sons e texturas está quebrada.")?;
    let logging = profile.logging(paths);
    log::debug!(
        target: "preparo",
        "{} usa {} bibliotecas, {} sons e texturas ({}) e começa em {}",
        profile.id,
        libraries.len(),
        objects(&index).count(),
        profile.assets_id(),
        profile.main_class().unwrap_or_default()
    );
    let mut files: Vec<_> = libraries.iter().filter_map(|library| library.download.clone()).collect();
    files.extend(asset_files(paths, &index));
    files.extend(logging.iter().map(|(file, _)| file.clone()));
    task.stage(format!("Baixando o Minecraft {}", instance.version));
    download_all(files, &reuse, repair, task)?;

    task.stage("Preparando os arquivos");
    let natives = unpack_natives(paths, &profile, &libraries)?;
    let legacy_assets = legacy_assets(paths, &profile, &index, &instance.game_dir(paths))?;
    if instance.id == REALMS_ID {
        realms::sync(&instance.game_dir(paths), repair, task)?;
    } else {
        boost::install(paths, instance, repair, task)?;
    }
    task.check()?;

    let mut classpath: Vec<_> =
        libraries.iter().filter(|library| !library.native).map(|library| paths.libraries().join(&library.path)).collect();
    classpath.push(client);
    let logging = logging.map(|(file, argument)| Logging { file: file.destination, argument });
    Ok(Prepared { profile, java, classpath, natives, legacy_assets, logging })
}

/// A version file never changes for a release, so the saved copy is enough.
fn version_file(paths: &Paths, id: &str) -> Result<Value> {
    let file = paths.version_json(id);
    let saved = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    if let Some(json) = saved.filter(|json| json["id"] == id && json["downloads"]["client"]["sha1"].is_string()) {
        return Ok(json);
    }
    let (url, sha1) = versions::address(paths, id)?;
    let bytes = http::get(&url)?;
    if !Checksum::Sha1(sha1).matches(&bytes[..])? {
        anyhow::bail!("O arquivo da versão {id} chegou diferente do original.");
    }
    platform::write_atomic(&file, &bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn objects(index: &Value) -> impl Iterator<Item = (&String, &str, u64)> {
    index["objects"].as_object().into_iter().flatten().filter_map(|(name, object)| {
        let hash = object["hash"].as_str().filter(|hash| hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
        Some((name, hash, object["size"].as_u64().unwrap_or(0)))
    })
}

fn object_path(hash: &str) -> String {
    format!("{}/{hash}", &hash[..2])
}

fn asset_files(paths: &Paths, index: &Value) -> Vec<Download> {
    objects(index)
        .map(|(_, hash, size)| {
            let relative = object_path(hash);
            let mut download = Download::new(format!("{ASSETS}{relative}"), paths.assets().join("objects").join(&relative));
            download.checksum = Some(Checksum::Sha1(hash.to_owned()));
            download.size = Some(size);
            download.reuse = Some(format!("assets/objects/{relative}"));
            download
        })
        .collect()
}

/// Old versions read sounds by name from a folder: shared for most, the game's own
/// `resources` for the first ones.
fn legacy_assets(paths: &Paths, profile: &Profile, index: &Value, game: &Path) -> Result<Option<PathBuf>> {
    let folder = if index["map_to_resources"] == true {
        game.join("resources")
    } else if index["virtual"] == true {
        paths.assets().join("virtual").join(profile.assets_id())
    } else {
        return Ok(None);
    };
    for (name, hash, size) in objects(index) {
        let target = crate::paths::join_safe(&folder, name)?;
        if target.metadata().is_ok_and(|meta| meta.len() == size) {
            continue;
        }
        std::fs::create_dir_all(target.parent().unwrap_or(&folder))?;
        std::fs::copy(paths.assets().join("objects").join(object_path(hash)), &target)?;
    }
    Ok(Some(folder))
}

/// Unpacks .dll and .so files once per version; the list of jars tells when it changed.
fn unpack_natives(paths: &Paths, profile: &Profile, libraries: &[Library]) -> Result<PathBuf> {
    let folder = paths.natives(&profile.id);
    std::fs::create_dir_all(&folder)?;
    let archives: Vec<_> = libraries.iter().filter(|library| library.native).map(|library| library.path.as_str()).collect();
    let marker = folder.join(".eternal-natives");
    let list = archives.join("\n");
    if !archives.is_empty() && std::fs::read_to_string(&marker).ok().as_ref() != Some(&list) {
        for archive in archives {
            log::trace!(target: "arquivos", "Abrindo {archive} em {}", folder.display());
            extract(&paths.libraries().join(archive), &folder, |entry| !entry.starts_with("META-INF/"))?;
        }
        std::fs::write(marker, list)?;
    }
    Ok(folder)
}

/// The same file under a second name, without using the space twice when the disk allows.
fn link(from: &Path, to: &Path) -> Result<()> {
    let size = |path: &Path| path.metadata().map(|meta| meta.len()).ok();
    if size(to).is_some() && size(to) == size(from) {
        return Ok(());
    }
    std::fs::create_dir_all(to.parent().unwrap_or(to))?;
    let _ = std::fs::remove_file(to);
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}
