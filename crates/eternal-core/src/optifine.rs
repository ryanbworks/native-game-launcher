//! OptiFine, fetched from its own site.
//!
//! Its license does not let anyone else distribute it, so every player's launcher asks
//! optifine.net for the file. Alone, it patches the game's jar on the player's computer;
//! with Forge or NeoForge it is one more file in the mods folder.

use crate::download::{Download, download_all, read_entry};
use crate::http;
use crate::loaders;
use crate::paths::Paths;
use crate::platform;
use crate::profile::Profile;
use crate::task::Task;
use crate::versions::LoaderKind;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const SITE: &str = "https://optifine.net";
pub const LIST: &str = "https://optifine.net/downloads";

/// One build, as the site lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub game: String,
    pub file: String,
    /// The Forge or NeoForge it was made with: a whole version or only the build number.
    pub partner: Option<(LoaderKind, String)>,
}

pub fn is_preview(file: &str) -> bool {
    file.starts_with("preview_")
}

/// `HD U M5`, the way players know it.
pub fn short_name(file: &str) -> String {
    let name = file.trim_end_matches(".jar").split('_').skip(if is_preview(file) { 3 } else { 2 });
    name.collect::<Vec<_>>().join(" ")
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let length = text[from..].find(end)?;
    Some(&text[from..from + length])
}

/// The names go into addresses and paths, so anything unexpected is refused.
fn safe(file: &str) -> bool {
    file.ends_with(".jar") && file.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// The best build of each game: the newest finished one, or a preview while there is none.
pub fn parse(page: &str) -> Vec<Build> {
    let mut builds = Vec::new();
    for section in page.split("<h2>Minecraft ").skip(1) {
        let Some(game) = section.split("</h2>").next() else { continue };
        // The site writes the first release of a series as 1.8.0; everyone else says 1.8.
        let game = if game.matches('.').count() == 2 { game.strip_suffix(".0").unwrap_or(game) } else { game };
        let rows: Vec<_> = section
            .split("<tr class='downloadLine")
            .skip(1)
            .filter_map(|row| {
                let mirror = between(row, "'colMirror'>", "</td>")?;
                let file = between(mirror, "adloadx?f=", "\"").filter(|file| safe(file))?;
                let partner = between(row, "'colForge'>", "<").and_then(|text| {
                    let (name, version) = text.trim().rsplit_once(' ')?;
                    let kind = if name == "NeoForge" { LoaderKind::NeoForge } else { LoaderKind::Forge };
                    let version = version.trim_start_matches('#');
                    version.starts_with(|first: char| first.is_ascii_digit()).then(|| (kind, version.to_owned()))
                });
                Some(Build { game: game.to_owned(), file: file.to_owned(), partner })
            })
            .collect();
        builds.extend(rows.iter().find(|build| !is_preview(&build.file)).or(rows.first()).cloned());
    }
    builds
}

/// The address of the file: the site hands out a short-lived key for each download.
fn address(file: &str) -> Result<String> {
    let page = http::get(&format!("{SITE}/adloadx?f={file}")).context("O site do OptiFine não respondeu.")?;
    let page = String::from_utf8_lossy(&page);
    let key = between(&page, &format!("downloadx?f={file}&x="), "'").or_else(|| between(&page, &format!("downloadx?f={file}&x="), "\""));
    let key = key.filter(|key| (8..=64).contains(&key.len()) && key.bytes().all(|byte| byte.is_ascii_hexdigit()));
    Ok(format!("{SITE}/downloadx?f={file}&x={}", key.context("O site do OptiFine mudou e não entregou o arquivo.")?))
}

/// The file as the site gives it, downloaded once.
pub fn jar(paths: &Paths, file: &str, repair: bool, task: &Task) -> Result<PathBuf> {
    if !safe(file) {
        bail!("Nome de OptiFine inválido.");
    }
    let jar = paths.downloads().join("optifine").join(file);
    let complete = || read_entry(&jar, "optifine/OptiFineTweaker.class").is_ok_and(|class| class.is_some());
    if jar.is_file() && (!repair || complete()) {
        return Ok(jar);
    }
    task.stage(format!("Baixando o OptiFine {}", short_name(file)));
    let _ = std::fs::remove_file(&jar);
    download_all(vec![Download::new(address(file)?, jar.clone())], &[], false, task)?;
    if !complete() {
        let _ = std::fs::remove_file(&jar);
        bail!("O OptiFine chegou incompleto. Tente de novo.");
    }
    Ok(jar)
}

/// OptiFine without any loader: patches the game's classes and lays its version over it.
pub fn install(paths: &Paths, game: &Profile, file: &str, java: &Path, repair: bool, task: &Task) -> Result<Profile> {
    let source = jar(paths, file, repair, task)?;
    let version = file.trim_end_matches(".jar").trim_start_matches("preview_").trim_start_matches("OptiFine_");
    let patched = format!("optifine/OptiFine/{version}/OptiFine-{version}.jar");
    let target = paths.libraries().join(&patched);
    // The patcher writes under another name, so a finished file is always a complete one.
    if repair || !target.is_file() {
        task.stage("Montando o OptiFine");
        let partial = target.with_extension("part.jar");
        std::fs::create_dir_all(target.parent().unwrap_or(&target))?;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let arguments = ["-cp", &text(&source), "optifine.Patcher", &text(&paths.version_jar(&game.game)), &text(&source), &text(&partial)];
        let log = paths.data.join("logs").join("optifine.log");
        std::fs::create_dir_all(paths.data.join("logs"))?;
        std::fs::write(&log, "")?;
        let done = loaders::run_java(java, &arguments.map(str::to_owned), &paths.shared(), &log, task);
        if !matches!(done, Ok(true)) || !read_entry(&partial, "optifine/OptiFineTweaker.class").is_ok_and(|class| class.is_some()) {
            let _ = std::fs::remove_file(&partial);
            done?;
            bail!("O OptiFine não aceitou este jogo. Detalhes em {}", log.display());
        }
        std::fs::rename(&partial, &target)?;
    }

    // Newer builds carry their own LaunchWrapper; the first ones use Mojang's.
    let carried = read_entry(&source, "launchwrapper-of.txt")?.map(|text| String::from_utf8_lossy(&text).trim().to_owned());
    let wrapper = match carried {
        Some(version) => {
            let name = format!("launchwrapper-of-{version}.jar");
            let path = format!("optifine/launchwrapper-of/{version}/{name}");
            let target = crate::paths::join_safe(&paths.libraries(), &path)?;
            if repair || !target.is_file() {
                platform::write_atomic(&target, &read_entry(&source, &name)?.context("O OptiFine veio sem o LaunchWrapper.")?)?;
            }
            local(&format!("optifine:launchwrapper-of:{version}"), &path)
        }
        None => json!({"name": "net.minecraft:launchwrapper:1.12"}),
    };
    game.with_loader(&version_file(game, version, local(&format!("optifine:OptiFine:{version}"), &patched), wrapper))
}

/// A library that is already in place and has nowhere to be downloaded from.
fn local(name: &str, path: &str) -> Value {
    json!({"name": name, "downloads": {"artifact": {"path": path, "url": ""}}})
}

fn version_file(game: &Profile, version: &str, optifine: Value, wrapper: Value) -> Value {
    let tweak = ["--tweakClass", "optifine.OptiFineTweaker"];
    let mut json = json!({
        "id": format!("OptiFine-{version}"),
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "libraries": [optifine, wrapper],
    });
    match game.old_arguments() {
        Some(line) => json["minecraftArguments"] = format!("{line} {}", tweak.join(" ")).into(),
        None => json["arguments"] = json!({"game": tweak}),
    }
    json
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(file: &str, forge: &str) -> String {
        format!(
            "<tr class='downloadLine x'><td class='colDownload'>\
             <a href=\"http://adfoc.us/serve/sitelinks/?id=475250&url=http://optifine.net/adloadx?f={file}&x=9f46\">Download</a></td>\
             <td class='colMirror'><a href=\"http://optifine.net/adloadx?f={file}\">(Mirror)</a></td>\
             <td class='colForge'>{forge}</td></tr>"
        )
    }

    #[test]
    fn a_finished_build_beats_a_newer_preview() {
        let page = [
            "<h2>Minecraft 26.3</h2>".to_owned(),
            row("OptiFine_26.3_HD_U_K3.jar", "NeoForge #119"),
            "<h2>Minecraft 1.20.4</h2>".to_owned(),
            row("preview_OptiFine_1.20.4_HD_U_I8_pre4.jar", "Forge 49.0.31"),
            row("preview_OptiFine_1.20.4_HD_U_I8_pre3.jar", "Forge N/A"),
            "<h2>Minecraft 1.8.9</h2>".to_owned(),
            row("preview_OptiFine_1.8.9_HD_U_M6_pre2.jar", "Forge #1902"),
            row("OptiFine_1.8.9_HD_U_M5.jar", "Forge #1902"),
            row("OptiFine_1.8.9_HD_U_L5.jar", "Forge #1902"),
            "<h2>Minecraft 1.9.0</h2>".to_owned(),
            row("OptiFine_1.9.0_HD_U_I5.jar", "Forge N/A"),
            "<h2>Minecraft 1.0</h2>".to_owned(),
            row("../../x.jar", "Forge N/A"),
        ]
        .concat();
        let build = |game: &str, file: &str, partner: Option<(LoaderKind, &str)>| Build {
            game: game.to_owned(),
            file: file.to_owned(),
            partner: partner.map(|(kind, version)| (kind, version.to_owned())),
        };
        assert_eq!(
            parse(&page),
            [
                build("26.3", "OptiFine_26.3_HD_U_K3.jar", Some((LoaderKind::NeoForge, "119"))),
                build("1.20.4", "preview_OptiFine_1.20.4_HD_U_I8_pre4.jar", Some((LoaderKind::Forge, "49.0.31"))),
                build("1.8.9", "OptiFine_1.8.9_HD_U_M5.jar", Some((LoaderKind::Forge, "1902"))),
                build("1.9", "OptiFine_1.9.0_HD_U_I5.jar", None),
            ]
        );
        assert_eq!(short_name("preview_OptiFine_1.20.4_HD_U_I8_pre4.jar"), "HD U I8 pre4");
        assert_eq!(short_name("OptiFine_1.8.9_HD_U_M5.jar"), "HD U M5");
    }

    #[test]
    fn it_is_added_to_the_games_own_arguments() {
        let wrapper = || json!({"name": "net.minecraft:launchwrapper:1.12"});
        let optifine = || local("optifine:OptiFine:x", "optifine/OptiFine/x/OptiFine-x.jar");
        let old = Profile::vanilla(json!({"id": "1.8.9", "minecraftArguments": "--username ${auth_player_name}"})).unwrap();
        let old = old.with_loader(&version_file(&old, "x", optifine(), wrapper())).unwrap();
        assert_eq!(old.game_arguments(&[]), ["--username", "${auth_player_name}", "--tweakClass", "optifine.OptiFineTweaker"]);
        let new = Profile::vanilla(json!({"id": "26.3", "arguments": {"game": ["--demo"], "jvm": ["-cp", "${classpath}"]}})).unwrap();
        let new = new.with_loader(&version_file(&new, "x", optifine(), wrapper())).unwrap();
        assert_eq!(new.game_arguments(&[]), ["--demo", "--tweakClass", "optifine.OptiFineTweaker"]);
        assert_eq!((new.id.as_str(), new.game.as_str()), ("OptiFine-x", "26.3"));
    }
}
