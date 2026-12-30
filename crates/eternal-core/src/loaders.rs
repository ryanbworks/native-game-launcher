//! Fabric, Quilt, Forge and NeoForge.
//!
//! Fabric and Quilt publish a ready version file. Forge and NeoForge publish an installer
//! that builds patched jars on the player's computer; it is read and executed step by step
//! here, so progress, cancelling and errors work like everything else.

use crate::download::{Download, download_all, extract, read_entry};
use crate::hash;
use crate::http;
use crate::paths::Paths;
use crate::platform::{self, SYSTEM};
use crate::profile::{self, Coordinate, FORGE_MAVEN, Profile};
use crate::task::Task;
use crate::versions::{Loader, LoaderKind};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// The loader's version laid over the game's. `java` runs the installer's steps.
pub fn install(paths: &Paths, game: &Profile, loader: &Loader, java: &Path, repair: bool, task: &Task) -> Result<Profile> {
    let name = loader.kind.name();
    task.stage(format!("Preparando o {name}"));
    match loader.kind {
        LoaderKind::Fabric => published(paths, game, loader, "https://meta.fabricmc.net/v2", "fabric-loader"),
        LoaderKind::Quilt => published(paths, game, loader, "https://meta.quiltmc.org/v3", "quilt-loader"),
        LoaderKind::Forge | LoaderKind::NeoForge => {
            let version = loader.version.as_deref().with_context(|| format!("Falta a versão do {name}."))?;
            installer(paths, game, loader.kind, version, java, repair, task)
        }
    }
    .with_context(|| format!("Não deu para instalar o {name}"))
}

/// The newest finished version of Fabric or Quilt for this game.
pub fn newest(kind: LoaderKind, game: &str) -> Result<Option<String>> {
    let site = match kind {
        LoaderKind::Fabric => "https://meta.fabricmc.net/v2",
        LoaderKind::Quilt => "https://meta.quiltmc.org/v3",
        _ => return Ok(None),
    };
    let list: Vec<Value> = http::get_json(&format!("{site}/versions/loader/{}", http::encode(game)))?;
    let version = |entry: &Value| entry["loader"]["version"].as_str().map(str::to_owned);
    let finished = list.iter().filter_map(version).find(|version| !version.contains('-'));
    Ok(finished.or_else(|| list.first().and_then(version)))
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn published(paths: &Paths, game: &Profile, loader: &Loader, site: &str, prefix: &str) -> Result<Profile> {
    let version = match &loader.version {
        Some(version) => version.clone(),
        None => newest(loader.kind, &game.game)?.context("Não existe para esta versão do Minecraft.")?,
    };
    let file = paths.version_json(&format!("{prefix}-{version}-{}", game.game));
    let json = match read_json(&file) {
        Some(json) => json,
        None => {
            let url = format!("{site}/versions/loader/{}/{}/profile/json", http::encode(&game.game), http::encode(&version));
            let bytes = http::get(&url)?;
            platform::write_atomic(&file, &bytes)?;
            serde_json::from_slice(&bytes)?
        }
    };
    game.with_loader(&json)
}

fn installer_urls(kind: LoaderKind, game: &str, version: &str) -> Vec<String> {
    if kind == LoaderKind::NeoForge {
        return vec![format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar")];
    }
    // Around 1.7 and 1.8 Forge repeated the game's version at the end.
    [format!("{game}-{version}"), format!("{game}-{version}-{game}")]
        .map(|full| format!("{FORGE_MAVEN}net/minecraftforge/forge/{full}/forge-{full}-installer.jar"))
        .into()
}

fn installer(paths: &Paths, game: &Profile, kind: LoaderKind, version: &str, java: &Path, repair: bool, task: &Task) -> Result<Profile> {
    let name = kind.name();
    let key = format!("{}-{}-{version}", name.to_lowercase(), game.game);
    // Written after the last step: its presence means the patched jars are complete.
    let marker = paths.versions().join("installed").join(format!("{key}.txt"));
    let saved = std::fs::read_to_string(&marker).ok().and_then(|id| read_json(&paths.version_json(id.trim())));
    if !repair && let Some(json) = saved {
        return game.with_loader(&json);
    }

    let jar = paths.downloads().join(format!("{key}-installer.jar"));
    let mut download = Download::new("", jar.clone());
    download.urls = installer_urls(kind, &game.game, version);
    task.stage(format!("Baixando o {name} {version}"));
    download_all(vec![download], &[], false, task)?;
    let entry = |name: &str| -> Result<Value> {
        let bytes = read_entry(&jar, name)?.with_context(|| format!("O instalador não tem {name}."))?;
        Ok(serde_json::from_slice(&bytes)?)
    };
    let result = (|| {
        let install = entry("install_profile.json")?;
        let json = match install.get("versionInfo") {
            Some(json) => {
                let target = Coordinate::parse(install["install"]["path"].as_str().context("Instalador incompleto.")?)?;
                let source = install["install"]["filePath"].as_str().context("Instalador incompleto.")?;
                let bytes = read_entry(&jar, source)?.context("Instalador incompleto.")?;
                platform::write_atomic(&paths.libraries().join(target.path()), &bytes)?;
                json.clone()
            }
            None => {
                let json = entry(install["json"].as_str().unwrap_or("version.json"))?;
                build(paths, game, &jar, &install, &json, name, java, task)?;
                json
            }
        };
        let id = json["id"].as_str().context("Instalador sem nome de versão.")?;
        platform::write_atomic(&paths.version_json(id), &serde_json::to_vec_pretty(&json)?)?;
        platform::write_atomic(&marker, id.as_bytes())?;
        game.with_loader(&json)
    })();
    // A damaged installer must not be found again by the next attempt.
    if result.is_err() && !task.is_cancelled() {
        let _ = std::fs::remove_file(&jar);
    }
    result
}

/// The modern installer: unpack its Maven folder, fetch its tools and run them in order.
#[allow(clippy::too_many_arguments)]
fn build(paths: &Paths, game: &Profile, jar: &Path, install: &Value, json: &Value, name: &str, java: &Path, task: &Task) -> Result<()> {
    let staging = paths.cache().join("installer");
    let _ = std::fs::remove_dir_all(&staging);
    extract(jar, &staging, |entry| entry.starts_with("maven/") || entry.starts_with("data/"))?;
    copy_tree(&staging.join("maven"), &paths.libraries())?;

    let mut tools = profile::libraries(&install["libraries"], paths)?;
    tools.extend(profile::libraries(&json["libraries"], paths)?);
    download_all(tools.into_iter().filter_map(|library| library.download).collect(), &paths.reusable(), false, task)?;

    let library = |text: &str| -> Result<PathBuf> { Ok(paths.libraries().join(Coordinate::parse(text)?.path())) };
    let mut data: HashMap<String, String> = [
        ("SIDE", "client".to_owned()),
        ("MINECRAFT_JAR", paths.version_jar(&game.game).to_string_lossy().into_owned()),
        ("MINECRAFT_VERSION", game.game.clone()),
        ("ROOT", paths.shared().to_string_lossy().into_owned()),
        ("INSTALLER", jar.to_string_lossy().into_owned()),
        ("LIBRARY_DIR", paths.libraries().to_string_lossy().into_owned()),
    ]
    .map(|(key, value)| (key.to_owned(), value))
    .into();
    for (key, sides) in install["data"].as_object().into_iter().flatten() {
        let value = sides["client"].as_str().unwrap_or_default();
        let value = if let Some(name) = bracketed(value) {
            library(name)?.to_string_lossy().into_owned()
        } else if let Some(literal) = quoted(value) {
            literal.to_owned()
        } else {
            crate::paths::join_safe(&staging, value.trim_start_matches('/'))?.to_string_lossy().into_owned()
        };
        data.insert(key.clone(), value);
    }
    let resolve = |text: &str| -> Result<String> {
        match bracketed(text) {
            Some(name) => Ok(library(name)?.to_string_lossy().into_owned()),
            None => Ok(substitute(quoted(text).unwrap_or(text), &data)),
        }
    };

    let steps: Vec<_> = install["processors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["sides"].as_array().is_none_or(|sides| sides.iter().any(|side| side == "client")))
        .collect();
    let log_file = paths.data.join("logs").join("loader-installer.log");
    std::fs::create_dir_all(paths.data.join("logs"))?;
    std::fs::write(&log_file, "")?;
    task.stage(format!("Montando o {name}"));
    for (index, step) in steps.iter().enumerate() {
        task.advance(index as u64, steps.len() as u64);
        let mut outputs = Vec::new();
        for (file, sha1) in step["outputs"].as_object().into_iter().flatten() {
            outputs.push((PathBuf::from(resolve(file)?), resolve(sha1.as_str().unwrap_or_default())?));
        }
        let ready = || outputs.iter().all(|(file, sha1)| hash::sha1_file(file).is_ok_and(|actual| actual == *sha1));
        if !outputs.is_empty() && ready() {
            continue;
        }
        let tool = library(step["jar"].as_str().context("Etapa sem programa.")?)?;
        let mut classpath = vec![tool.to_string_lossy().into_owned()];
        for entry in step["classpath"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            classpath.push(library(entry)?.to_string_lossy().into_owned());
        }
        let arguments = step["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(resolve).collect::<Result<Vec<_>>>()?;
        let mut command = vec!["-cp".to_owned(), classpath.join(SYSTEM.path_separator), main_class(&tool)?];
        command.extend(arguments);
        log::debug!(target: "preparo", "Etapa {} de {}: {}", index + 1, steps.len(), command[2..].join(" "));
        let finished = run_java(java, &command, &paths.shared(), &log_file, task)?;
        if !finished || (!outputs.is_empty() && !ready()) {
            bail!("A etapa {} de {} falhou. Detalhes em {}", index + 1, steps.len(), log_file.display());
        }
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// Runs a tool to the end, adding what it says to `file`; the answer is whether it went well.
pub(crate) fn run_java(java: &Path, arguments: &[String], folder: &Path, file: &Path, task: &Task) -> Result<bool> {
    let log = std::fs::OpenOptions::new().append(true).open(file)?;
    let mut child = platform::quiet_command(java)
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("Não deu para abrir o Java.")?;
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let text = crate::log_reader::last_part(file).unwrap_or_default();
                let lines: Vec<_> = text.lines().collect();
                let end = lines[lines.len().saturating_sub(40)..].join("\n");
                log::error!(target: "preparo", "O programa terminou com {status}. Fim do que ele escreveu:\n{end}");
            }
            return Ok(status.success());
        }
        if task.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            task.check()?;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn bracketed(text: &str) -> Option<&str> {
    text.strip_prefix('[')?.strip_suffix(']')
}
fn quoted(text: &str) -> Option<&str> {
    text.strip_prefix('\'')?.strip_suffix('\'')
}

/// Replaces every `{KEY}` that has a value.
fn substitute(text: &str, data: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out += &rest[..start];
        rest = &rest[start..];
        let known = rest.find('}').and_then(|end| Some((end, data.get(&rest[1..end])?)));
        match known {
            Some((end, value)) => {
                out += value;
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn main_class(jar: &Path) -> Result<String> {
    let manifest = read_entry(jar, "META-INF/MANIFEST.MF")?.unwrap_or_default();
    let manifest = String::from_utf8_lossy(&manifest).replace("\r\n", "\n").replace("\n ", "");
    let class = manifest.lines().find_map(|line| line.strip_prefix("Main-Class:")).context("Programa do instalador sem início.")?;
    Ok(class.trim().to_owned())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(from) else { return Ok(()) };
    std::fs::create_dir_all(to)?;
    for entry in entries {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_values_are_replaced() {
        let data = HashMap::from([("ROOT".to_owned(), "C:/jogo".to_owned()), ("SIDE".to_owned(), "client".to_owned())]);
        assert_eq!(substitute("{ROOT}/libraries/{SIDE}", &data), "C:/jogo/libraries/client");
        assert_eq!(substitute("{NADA} e {", &data), "{NADA} e {");
        assert_eq!(bracketed("[a:b:1]"), Some("a:b:1"));
        assert_eq!(quoted("'abc'"), Some("abc"));
        assert_eq!(quoted("abc"), None);
    }

    #[test]
    fn old_forge_repeats_the_game_version() {
        let urls = installer_urls(LoaderKind::Forge, "1.7.10", "10.13.4.1614");
        assert!(urls[1].ends_with("/1.7.10-10.13.4.1614-1.7.10/forge-1.7.10-10.13.4.1614-1.7.10-installer.jar"));
    }
}
