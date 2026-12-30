//! Mojang's version files: which libraries and arguments a version needs on this system.

use crate::download::Download;
use crate::hash::Checksum;
use crate::paths::{Paths, join_safe};
use crate::platform::SYSTEM;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::HashSet;

pub const MOJANG_LIBRARIES: &str = "https://libraries.minecraft.net/";
pub const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/";

/// `group:artifact:version[:classifier][@extension]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Coordinate {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub extension: String,
}

impl Coordinate {
    pub fn parse(text: &str) -> Result<Self> {
        let (name, extension) = text.split_once('@').unwrap_or((text, "jar"));
        let parts: Vec<_> = name.split(':').collect();
        let (3 | 4) = parts.len() else { bail!("Biblioteca com nome inválido: {text}") };
        Ok(Self {
            group: parts[0].to_owned(),
            artifact: parts[1].to_owned(),
            version: parts[2].to_owned(),
            classifier: parts.get(3).map(|part| (*part).to_owned()),
            extension: extension.to_owned(),
        })
    }

    /// Where it sits inside a libraries folder or a Maven site.
    pub fn path(&self) -> String {
        let classifier = self.classifier.as_ref().map(|name| format!("-{name}")).unwrap_or_default();
        format!(
            "{}/{artifact}/{version}/{artifact}-{version}{classifier}.{}",
            self.group.replace('.', "/"),
            self.extension,
            artifact = self.artifact,
            version = self.version,
        )
    }

    /// Two of these cannot be in the class path together, whatever their versions.
    fn key(&self) -> (String, String, Option<String>) {
        (self.group.clone(), self.artifact.clone(), self.classifier.clone())
    }
}

fn number(text: &str) -> Vec<u32> {
    text.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

/// Whether a list of allow/disallow rules lets something through on this system.
fn allowed(rules: Option<&Value>, features: &[&str]) -> bool {
    let Some(rules) = rules.and_then(Value::as_array) else { return true };
    let mut allow = false;
    for rule in rules {
        let os = &rule["os"];
        let matches_os = os["name"].as_str().is_none_or(|name| name == SYSTEM.os)
            && os["arch"].as_str().is_none_or(|arch| arch == SYSTEM.arch)
            // Every Windows that runs this launcher is newer than the versions told apart here.
            && os["versionRange"]["max"].as_str().is_none_or(|max| number(max) > number("10.0.19045"));
        let matches_features = rule["features"]
            .as_object()
            .is_none_or(|wanted| wanted.iter().all(|(name, value)| value.as_bool() == Some(features.contains(&name.as_str()))));
        if matches_os && matches_features {
            allow = rule["action"] == "allow";
        }
    }
    allow
}

fn expand(list: Option<&Value>, features: &[&str]) -> Vec<String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let mut arguments = Vec::new();
    for entry in list.and_then(Value::as_array).into_iter().flatten() {
        if let Some(argument) = text(entry) {
            arguments.push(argument);
        } else if allowed(entry.get("rules"), features) {
            match &entry["value"] {
                Value::Array(values) => arguments.extend(values.iter().filter_map(text)),
                value => arguments.extend(text(value)),
            }
        }
    }
    arguments
}

pub struct Library {
    pub path: String,
    pub download: Option<Download>,
    /// Holds .dll or .so files to unpack instead of classes to load.
    pub native: bool,
}

/// A version file, already joined with the one it inherits from.
#[derive(Clone, Debug)]
pub struct Profile {
    pub id: String,
    /// The Minecraft version underneath any loader.
    pub game: String,
    json: Value,
}

impl Profile {
    pub fn vanilla(json: Value) -> Result<Self> {
        let id = json["id"].as_str().context("Arquivo de versão sem nome.")?.to_owned();
        Ok(Self { game: id.clone(), id, json })
    }

    /// Lays a loader's version file over the game's.
    pub fn with_loader(&self, loader: &Value) -> Result<Self> {
        let id = loader["id"].as_str().context("O mod loader não disse o nome da versão.")?.to_owned();
        let mut json = self.json.clone();
        for key in ["id", "mainClass", "minecraftArguments", "javaVersion", "logging", "type"] {
            // Loaders write "logging": {} meaning "the same as the game".
            if let Some(value) = loader.get(key).filter(|value| value.as_object().is_none_or(|object| !object.is_empty())) {
                json[key] = value.clone();
            }
        }
        for key in ["game", "jvm"] {
            if let Some(extra) = loader["arguments"][key].as_array() {
                let mut list = json["arguments"][key].as_array().cloned().unwrap_or_default();
                list.extend(extra.iter().cloned());
                json["arguments"][key] = list.into();
            }
        }
        // The loader's libraries come first and replace other versions of the same ones.
        let own = loader["libraries"].as_array().cloned().unwrap_or_default();
        let key = |library: &Value| library["name"].as_str().and_then(|name| Coordinate::parse(name).ok()).map(|name| name.key());
        let replaced: HashSet<_> = own.iter().filter_map(key).collect();
        let inherited = json["libraries"].as_array().cloned().unwrap_or_default();
        let kept = inherited.into_iter().filter(|library| key(library).is_none_or(|key| !replaced.contains(&key)));
        json["libraries"] = own.into_iter().chain(kept).collect::<Vec<_>>().into();
        Ok(Self { id, game: self.game.clone(), json })
    }

    pub fn main_class(&self) -> Result<&str> {
        self.json["mainClass"].as_str().context("A versão não diz como abrir o jogo.")
    }
    pub fn java_component(&self) -> &str {
        self.json["javaVersion"]["component"].as_str().unwrap_or("jre-legacy")
    }
    pub fn java_major(&self) -> u64 {
        self.json["javaVersion"]["majorVersion"].as_u64().unwrap_or(8)
    }
    pub fn assets_id(&self) -> &str {
        self.json["assetIndex"]["id"].as_str().unwrap_or("legacy")
    }
    pub fn kind(&self) -> &str {
        self.json["type"].as_str().unwrap_or("release")
    }
    /// The single line versions up to 1.12.2 keep their arguments in.
    pub fn old_arguments(&self) -> Option<&str> {
        self.json["minecraftArguments"].as_str()
    }
    pub fn supports_quick_play(&self) -> bool {
        self.json["arguments"]["game"].to_string().contains("is_quick_play_singleplayer")
    }

    pub fn client(&self, paths: &Paths) -> Result<Download> {
        let client = &self.json["downloads"]["client"];
        let mut download = described(client, paths.version_jar(&self.game)).context("Esta versão não tem cliente para baixar.")?;
        download.reuse = Some(format!("versions/{0}/{0}.jar", self.game));
        Ok(download)
    }

    pub fn asset_index(&self, paths: &Paths) -> Result<Download> {
        let file = paths.assets().join("indexes").join(format!("{}.json", self.assets_id()));
        described(&self.json["assetIndex"], file).context("Esta versão não tem lista de sons e texturas.")
    }

    /// The log configuration Mojang ships, which turns off the Log4Shell hole in old versions.
    pub fn logging(&self, paths: &Paths) -> Option<(Download, String)> {
        let client = &self.json["logging"]["client"];
        let name = client["file"]["id"].as_str()?;
        let file = join_safe(&paths.assets().join("log_configs"), name).ok()?;
        let argument = client["argument"].as_str()?.replace("${path}", &file.to_string_lossy());
        Some((described(&client["file"], file)?, argument))
    }

    /// Libraries this system needs.
    pub fn libraries(&self, paths: &Paths) -> Result<Vec<Library>> {
        libraries(&self.json["libraries"], paths)
    }

    /// Arguments for Java, before the main class. Placeholders are left for the launch.
    pub fn jvm_arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        for entry in expand(self.json["arguments"].get("default-user-jvm"), &[]) {
            // The launcher chooses the memory; these would compete with it.
            if !["-XX:ErgoHeapSizeLimit", "-XX:MaxRAMPercentage", "-XX:+AlwaysPreTouch", "-Xm"].iter().any(|own| entry.starts_with(own)) {
                arguments.push(entry);
            }
        }
        let own = expand(self.json["arguments"].get("jvm"), &[]);
        if own.is_empty() {
            // Versions up to 1.12.2 leave these to the launcher.
            if cfg!(windows) {
                arguments.push("-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump".into());
            }
            arguments.extend(["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"].map(String::from));
        }
        arguments.extend(own);
        arguments
    }

    pub fn game_arguments(&self, features: &[&str]) -> Vec<String> {
        match self.json["minecraftArguments"].as_str() {
            Some(line) => {
                let mut arguments: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
                if features.contains(&"has_custom_resolution") {
                    arguments.extend(["--width", "${resolution_width}", "--height", "${resolution_height}"].map(String::from));
                }
                arguments
            }
            None => expand(self.json["arguments"].get("game"), features),
        }
    }
}

pub fn libraries(list: &Value, paths: &Paths) -> Result<Vec<Library>> {
    let mut result = Vec::new();
    for library in list.as_array().into_iter().flatten() {
        if !allowed(library.get("rules"), &[]) || library["clientreq"] == false {
            continue;
        }
        let name = library["name"].as_str().context("Biblioteca sem nome.")?;
        let coordinate = Coordinate::parse(name)?;
        // Mojang lists the files of every processor; only this one's can be loaded.
        let foreign = ["-x86", "-arm64", "-aarch_64", "-arm64-v8a"];
        if SYSTEM.arch == "x86_64" && coordinate.classifier.as_ref().is_some_and(|name| foreign.iter().any(|arch| name.ends_with(arch))) {
            continue;
        }
        let downloads = &library["downloads"];
        if let Some(classifier) = library["natives"][SYSTEM.os].as_str() {
            let bits = if SYSTEM.arch == "x86" { "32" } else { "64" };
            let classifier = classifier.replace("${arch}", bits);
            let native = Coordinate { classifier: Some(classifier.clone()), ..coordinate.clone() };
            result.push(resolve(&downloads["classifiers"][&classifier], native.path(), library, paths, true)?);
            // An entry with only natives has no classes of its own.
            if downloads["artifact"].is_null() {
                continue;
            }
        }
        // Text Forge puts in the class path only for its installer is told apart by extension.
        result.push(resolve(&downloads["artifact"], coordinate.path(), library, paths, false)?);
    }
    Ok(result)
}

fn resolve(descriptor: &Value, default_path: String, library: &Value, paths: &Paths, native: bool) -> Result<Library> {
    let path = descriptor["path"].as_str().map_or(default_path, str::to_owned);
    let destination = join_safe(&paths.libraries(), &path)?;
    let download = if descriptor.is_null() {
        // Old Forge, Fabric and Quilt only name the Maven site.
        let site = library["url"].as_str().filter(|url| !url.is_empty()).unwrap_or(MOJANG_LIBRARIES);
        let site = site.replace("http://", "https://").trim_end_matches('/').to_owned() + "/";
        let mut download = Download::new(format!("{site}{path}"), destination);
        download.urls.extend([MOJANG_LIBRARIES, FORGE_MAVEN].iter().filter(|other| **other != site).map(|other| format!("{other}{path}")));
        download.checksum = library["sha1"].as_str().map(|sha1| Checksum::Sha1(sha1.to_owned()));
        download.size = library["size"].as_u64();
        Some(download)
    } else {
        // An empty address means the installer carries the file or builds it.
        described(descriptor, destination)
    };
    let reuse = format!("libraries/{path}");
    Ok(Library { path, native, download: download.map(|download| Download { reuse: Some(reuse), ..download }) })
}

fn described(descriptor: &Value, destination: std::path::PathBuf) -> Option<Download> {
    let url = descriptor["url"].as_str().filter(|url| !url.is_empty())?;
    let mut download = Download::new(url, destination);
    download.checksum = descriptor["sha1"].as_str().filter(|sha1| !sha1.is_empty()).map(|sha1| Checksum::Sha1(sha1.to_owned()));
    download.size = descriptor["size"].as_u64().filter(|size| *size > 0);
    Some(download)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maven_names_become_paths() {
        let path = |name: &str| Coordinate::parse(name).unwrap().path();
        assert_eq!(path("a.b:c:1"), "a/b/c/1/c-1.jar");
        assert_eq!(path("a.b:c:1:natives-linux"), "a/b/c/1/c-1-natives-linux.jar");
        assert_eq!(path("a:c:1:mappings@txt"), "a/c/1/c-1-mappings.txt");
        assert!(Coordinate::parse("a:b").is_err());
    }

    #[test]
    fn rules_follow_the_system() {
        let other = if SYSTEM.os == "windows" { "linux" } else { "windows" };
        assert!(allowed(None, &[]));
        assert!(allowed(Some(&json!([{"action": "allow", "os": {"name": SYSTEM.os}}])), &[]));
        assert!(!allowed(Some(&json!([{"action": "allow", "os": {"name": other}}])), &[]));
        assert!(!allowed(Some(&json!([{"action": "allow"}, {"action": "disallow", "os": {"name": SYSTEM.os}}])), &[]));
        let demo = json!([{"action": "allow", "features": {"is_demo_user": true}}]);
        assert!(!allowed(Some(&demo), &[]));
        assert!(allowed(Some(&demo), &["is_demo_user"]));
    }

    #[test]
    fn a_loader_replaces_only_its_libraries() {
        let game = Profile::vanilla(json!({
            "id": "1.0", "mainClass": "Game", "logging": {"client": {}},
            "libraries": [{"name": "org.ow2.asm:asm:9.3"}, {"name": "x:y:1"}, {"name": "x:y:1:natives-linux"}],
            "arguments": {"game": ["--a"], "jvm": ["-cp", "${classpath}"]}
        }))
        .unwrap();
        let loader = json!({"id": "loader-1.0", "inheritsFrom": "1.0", "mainClass": "Loader", "logging": {},
            "libraries": [{"name": "org.ow2.asm:asm:9.8"}], "arguments": {"game": ["--b"], "jvm": []}});
        let joined = game.with_loader(&loader).unwrap();
        let names: Vec<_> = joined.json["libraries"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["org.ow2.asm:asm:9.8", "x:y:1", "x:y:1:natives-linux"]);
        assert_eq!((joined.id.as_str(), joined.game.as_str(), joined.main_class().unwrap()), ("loader-1.0", "1.0", "Loader"));
        assert_eq!(joined.game_arguments(&[]), ["--a", "--b"]);
        assert!(joined.json["logging"]["client"].is_object());
    }

    #[test]
    fn old_versions_get_the_default_java_arguments() {
        let old = Profile::vanilla(json!({"id": "1.7.10", "minecraftArguments": "--username ${auth_player_name}"})).unwrap();
        assert!(old.jvm_arguments().ends_with(&["-cp".to_owned(), "${classpath}".to_owned()]));
        assert_eq!(old.game_arguments(&[]), ["--username", "${auth_player_name}"]);
        assert_eq!(old.java_component(), "jre-legacy");
    }
}
