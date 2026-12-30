//! Finds and installs mods from Modrinth.

use crate::download::{Download, download_all};
use crate::hash::Checksum;
use crate::http;
use crate::instance::Instance;
use crate::paths::{Paths, join_safe};
use crate::task::Task;
use crate::versions::LoaderKind;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const API: &str = "https://api.modrinth.com/v2";

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Project {
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub downloads: u64,
}

#[derive(Deserialize)]
struct Search {
    hits: Vec<Project>,
}
#[derive(Deserialize)]
struct Version {
    project_id: String,
    files: Vec<File>,
    loaders: Vec<String>,
    version_type: String,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}
#[derive(Deserialize)]
struct File {
    url: String,
    filename: String,
    primary: bool,
    size: u64,
    hashes: Hashes,
}
#[derive(Deserialize)]
struct Hashes {
    sha512: String,
}
#[derive(Deserialize)]
struct Dependency {
    version_id: Option<String>,
    project_id: Option<String>,
    dependency_type: String,
}

fn loader_of(instance: &Instance) -> Result<LoaderKind> {
    instance.loader.as_ref().map(|loader| loader.kind).context("Esta instalação não tem Fabric, Forge, NeoForge nem Quilt.")
}

/// What the loader can open: Quilt also runs the mods made for Fabric.
fn accepted(kind: LoaderKind) -> Vec<&'static str> {
    if kind == LoaderKind::Quilt { vec![kind.id(), LoaderKind::Fabric.id()] } else { vec![kind.id()] }
}

/// Mods that work with this installation; an empty text lists the most downloaded.
pub fn search(instance: &Instance, text: &str) -> Result<Vec<Project>> {
    let loaders: Vec<_> = accepted(loader_of(instance)?).iter().map(|name| format!("categories:{name}")).collect();
    let facets = json!([["project_type:mod"], [format!("versions:{}", instance.version)], loaders]);
    let order = if text.trim().is_empty() { "downloads" } else { "relevance" };
    let url =
        format!("{API}/search?limit=30&index={order}&query={}&facets={}", http::encode(text.trim()), http::encode(&facets.to_string()));
    Ok(http::get_json::<Search>(&url)?.hits)
}

/// Mods to download, each with the ones it needs.
struct Basket<'a> {
    instance: &'a Instance,
    loaders: Vec<&'static str>,
    folder: PathBuf,
    seen: HashSet<String>,
    /// Projects already in the folder, whoever put them there.
    present: HashSet<String>,
    downloads: Vec<Download>,
}

impl<'a> Basket<'a> {
    fn new(paths: &Paths, instance: &'a Instance) -> Result<Self> {
        Ok(Self {
            instance,
            loaders: accepted(loader_of(instance)?),
            folder: instance.game_dir(paths).join("mods"),
            seen: HashSet::new(),
            present: HashSet::new(),
            downloads: Vec::new(),
        })
    }

    /// The newest finished version for this game, or the newest of all while there is none.
    fn newest(&self, project: &str) -> Result<Option<Version>> {
        let filter = |values: &[&str]| http::encode(&json!(values).to_string());
        let url = format!(
            "{API}/project/{}/version?include_changelog=false&loaders={}&game_versions={}",
            http::encode(project),
            filter(&self.loaders),
            filter(&[&self.instance.version])
        );
        let mut versions: Vec<Version> = http::get_json(&url)?;
        let index = versions.iter().position(|version| version.version_type == "release").unwrap_or(0);
        let file = versions.get(index).and_then(|version| version.files.first()).map(|file| file.filename.as_str());
        log::debug!(target: "mods", "{project}: {} versões servem, fica {}", versions.len(), file.unwrap_or("nenhuma"));
        Ok((index < versions.len()).then(|| versions.swap_remove(index)))
    }

    /// Adds a project and everything it needs; false when it has nothing for this game.
    fn add(&mut self, project: &str, task: &Task) -> Result<bool> {
        let Some(first) = self.newest(project)? else { return Ok(false) };
        // Asked by name, but dependencies come by number: only the number tells them apart.
        if !self.seen.insert(first.project_id.clone()) {
            return Ok(true);
        }
        let mut pending = vec![first];
        while let Some(version) = pending.pop() {
            task.check()?;
            if self.seen.len() > 60 {
                bail!("Este mod pede mods demais.");
            }
            let file = version.files.iter().find(|file| file.primary).or(version.files.first()).context("O mod veio sem arquivo.")?;
            if !file.url.starts_with("https://cdn.modrinth.com/") || !file.filename.ends_with(".jar") {
                bail!("O Modrinth respondeu de um jeito inesperado.");
            }
            let mut download = Download::new(&file.url, join_safe(&self.folder, &file.filename)?);
            download.checksum = Some(Checksum::Sha512(file.hashes.sha512.clone()));
            download.size = Some(file.size);
            self.downloads.push(download);
            for dependency in version.dependencies.iter().filter(|dependency| dependency.dependency_type == "required") {
                let Some(id) = dependency.project_id.clone() else { continue };
                if self.present.contains(&id) || !self.seen.insert(id.clone()) {
                    continue;
                }
                // Iris only works with the exact Sodium it names.
                let exact = match &dependency.version_id {
                    Some(version) => http::get_json::<Version>(&format!("{API}/version/{}", http::encode(version))).ok(),
                    None => None,
                };
                let fits = |version: &Version| version.loaders.iter().any(|name| self.loaders.contains(&name.as_str()));
                pending.push(match exact.filter(fits) {
                    Some(version) => version,
                    None => {
                        let newest = self.newest(&id)?;
                        newest.with_context(|| format!("Falta um mod necessário para o Minecraft {}.", self.instance.version))?
                    }
                });
            }
        }
        Ok(true)
    }

    /// Downloads everything and tells the names of the files.
    fn fetch(self, task: &Task) -> Result<Vec<String>> {
        let name = |download: &Download| download.destination.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let names: Vec<_> = self.downloads.iter().map(name).collect();
        // A mod the player turned off stays off.
        let wanted = self.downloads.into_iter().filter(|download| !self.folder.join(format!("{}.disabled", name(download))).is_file());
        task.stage("Baixando os mods");
        download_all(wanted.collect(), &[], true, task)?;
        Ok(names)
    }
}

/// Recognizes the mods of a folder by their contents. Two copies of the same mod under
/// different names stop the game from opening.
fn projects_in(folder: &std::path::Path) -> HashSet<String> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let hashes: Vec<_> = files
        .filter(|file| file.extension().is_some_and(|kind| kind == "jar"))
        .filter_map(|file| crate::hash::sha1_file(&file).ok())
        .collect();
    if hashes.is_empty() {
        return HashSet::new();
    }
    let answer = http::post_json(&format!("{API}/version_files"), &json!({"hashes": hashes, "algorithm": "sha1"}));
    let found = answer.and_then(|answer| answer.json::<HashMap<String, Version>>()).unwrap_or_default();
    log::debug!(target: "mods", "O Modrinth reconheceu {} de {} mods da pasta", found.len(), hashes.len());
    found.into_values().map(|version| version.project_id).collect()
}

/// Installs the newest version for this game, along with every mod it needs.
pub fn install(paths: &Paths, instance: &Instance, project: &str, task: &Task) -> Result<Vec<String>> {
    task.stage("Procurando o mod");
    let mut basket = Basket::new(paths, instance)?;
    basket.present = projects_in(&basket.folder);
    if basket.present.contains(project) {
        bail!("Este mod já está na pasta.");
    }
    if !basket.add(project, task)? {
        bail!("Não existe versão deste mod para o Minecraft {}.", instance.version);
    }
    basket.fetch(task)
}

/// Who draws the world, each with the shaders that work with it.
const RENDERERS: [(&str, &str); 2] = [("sodium", "iris"), ("embeddium", "oculus")];
/// The rest of the boost; within each group, the first one that exists for the game.
const EXTRAS: [&[&str]; 5] = [&["lithium", "radium"], &["ferrite-core"], &["immediatelyfast"], &["entityculling"], &["modernfix"]];

/// Installs Sodium, Iris and company: whatever of them exists for this game and loader.
pub fn install_boost(paths: &Paths, instance: &Instance, task: &Task) -> Result<Vec<String>> {
    task.stage("Escolhendo os mods de otimização");
    let mut basket = Basket::new(paths, instance)?;
    let mut found = false;
    for (renderer, shaders) in RENDERERS {
        if basket.newest(renderer)?.is_some() {
            // Shaders go first because they decide which version of the renderer to use.
            basket.add(shaders, task)?;
            found = basket.add(renderer, task)?;
            break;
        }
    }
    if !found {
        bail!("O Sodium não existe para o Minecraft {} com {}.", instance.version, loader_of(instance)?.name());
    }
    for group in EXTRAS {
        for project in group {
            if basket.add(project, task)? {
                break;
            }
        }
    }
    basket.fetch(task)
}
