//! The Java each version asks for, from the same place as the official launcher, for any
//! system. The player never installs Java.

use crate::download::{Download, download_all};
use crate::hash::Checksum;
use crate::http;
use crate::paths::{Paths, join_safe};
use crate::platform::SYSTEM;
use crate::profile::Profile;
use crate::task::Task;
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const RUNTIMES: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

fn executable(runtime: &Path) -> PathBuf {
    runtime.join("bin").join(SYSTEM.java_executable)
}

/// The Java 8 and 17 that previous versions of this launcher installed.
fn from_previous_version(paths: &Paths, major: u64) -> Option<PathBuf> {
    let runtime = paths.java().join(major.to_string());
    let release = std::fs::read_to_string(runtime.join("release")).ok()?;
    let wanted = if major == 8 { "JAVA_VERSION=\"1.8".to_owned() } else { format!("JAVA_VERSION=\"{major}") };
    let java = executable(&runtime);
    (release.contains(&wanted) && java.is_file()).then_some(java)
}

pub fn ensure(paths: &Paths, profile: &Profile, repair: bool, task: &Task) -> Result<PathBuf> {
    let (component, major) = (profile.java_component(), profile.java_major());
    log::debug!(target: "preparo", "Esta versão pede o Java {major} ({component})");
    if !repair && let Some(java) = from_previous_version(paths, major) {
        log::debug!(target: "preparo", "Java da versão anterior do launcher: {}", java.display());
        return Ok(java);
    }
    let runtime = paths.java().join(component);
    let java = executable(&runtime);
    let marker = runtime.join("eternal-ready");
    if !repair && marker.is_file() && java.is_file() {
        return Ok(java);
    }
    task.stage(format!("Baixando o Java {major}"));
    let list: Value = http::get_json(RUNTIMES).context("Não deu para consultar o Java.")?;
    let address = list[SYSTEM.java_runtime][component][0]["manifest"]["url"]
        .as_str()
        .with_context(|| format!("Não existe Java {major} para este sistema."))?;
    let manifest: Value = http::get_json(address).context("Não deu para consultar o Java.")?;
    let files = manifest["files"].as_object().context("A lista de arquivos do Java veio vazia.")?;
    let mut downloads = Vec::new();
    #[cfg(unix)]
    let mut links = Vec::new();
    for (name, entry) in files {
        let destination = join_safe(&runtime, name)?;
        match entry["type"].as_str() {
            Some("directory") => std::fs::create_dir_all(destination)?,
            Some("file") => {
                let raw = &entry["downloads"]["raw"];
                let mut download = Download::new(raw["url"].as_str().context("Arquivo do Java sem endereço.")?, destination);
                download.checksum = raw["sha1"].as_str().map(|sha1| Checksum::Sha1(sha1.to_owned()));
                download.size = raw["size"].as_u64();
                download.executable = entry["executable"] == true;
                downloads.push(download);
            }
            #[cfg(unix)]
            Some("link") => links.push((destination, entry["target"].as_str().unwrap_or_default().to_owned())),
            _ => {}
        }
    }
    download_all(downloads, &[], repair, task)?;
    #[cfg(unix)]
    for (link, target) in links {
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(target, link)?;
    }
    std::fs::write(marker, "")?;
    java.is_file().then_some(java).context("O Java baixado não tem o programa principal.")
}
