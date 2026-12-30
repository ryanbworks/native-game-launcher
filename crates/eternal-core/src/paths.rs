//! Where everything lives inside the data folder:
//!
//! ```text
//! settings.json, state.json   preferences and what the launcher remembers
//! account/                    saved sessions
//! instances/<id>/             one folder per installation: instance.json and minecraft/
//! games/eternal/              the group's modpack, in the same place as previous versions
//! shared/                     versions, libraries, assets and natives used by every installation
//! java/<component>/           Java runtimes
//! cache/                      safe to delete
//! logs/                       what happened in the last sessions
//! skins/                      the player's gallery of skins
//! lixeira/                    installations the player removed, until they empty it
//! ```

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    /// `ETERNAL_DATA_DIR` when set, else a `dados` folder next to the program (portable use),
    /// else the system's place:
    /// `%APPDATA%\.eternal-launcher` on Windows and `~/.local/share/eternal-launcher` on Linux.
    pub fn system() -> Self {
        if let Some(custom) = std::env::var_os("ETERNAL_DATA_DIR").filter(|value| !value.is_empty()) {
            return Self { data: custom.into() };
        }
        if let Some(portable) = std::env::current_exe().ok().and_then(|program| portable(&program)) {
            return Self { data: portable };
        }
        let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let data = if cfg!(windows) {
            folder("APPDATA").unwrap_or_default().join(".eternal-launcher")
        } else {
            folder("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| folder("HOME").unwrap_or_default().join(".local/share"))
                .join("eternal-launcher")
        };
        Self { data }
    }

    pub fn instances(&self) -> PathBuf {
        self.data.join("instances")
    }
    pub fn realms_game(&self) -> PathBuf {
        self.data.join("games").join("eternal")
    }
    pub fn account(&self) -> PathBuf {
        self.data.join("account")
    }
    pub fn cache(&self) -> PathBuf {
        self.data.join("cache")
    }
    pub fn downloads(&self) -> PathBuf {
        self.cache().join("downloads")
    }
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    pub fn skins(&self) -> PathBuf {
        self.data.join("skins")
    }
    /// Installations taken off the shelf, worlds included.
    pub fn trash(&self) -> PathBuf {
        self.data.join("lixeira")
    }
    pub fn java(&self) -> PathBuf {
        self.data.join("java")
    }
    pub fn shared(&self) -> PathBuf {
        self.data.join("shared")
    }
    pub fn versions(&self) -> PathBuf {
        self.shared().join("versions")
    }
    pub fn libraries(&self) -> PathBuf {
        self.shared().join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.shared().join("assets")
    }
    pub fn natives(&self, version: &str) -> PathBuf {
        self.shared().join("natives").join(version)
    }
    pub fn version_json(&self, version: &str) -> PathBuf {
        self.versions().join(version).join(format!("{version}.json"))
    }
    pub fn version_jar(&self, version: &str) -> PathBuf {
        self.versions().join(version).join(format!("{version}.jar"))
    }

    /// Game folders that may already hold the same Mojang files: earlier versions of this
    /// launcher and the official one. Files are copied from them, never changed.
    pub fn reusable(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.realms_game(), self.data.join("games").join("vanilla-1.8.9")];
        let official = if cfg!(windows) { std::env::var_os("APPDATA") } else { std::env::var_os("HOME") };
        if let Some(official) = official {
            roots.push(Path::new(&official).join(".minecraft"));
        }
        roots.retain(|root| root.is_dir());
        roots
    }
}

fn portable(program: &Path) -> Option<PathBuf> {
    let folder = program.parent()?.join("dados");
    folder.is_dir().then_some(folder)
}

/// Joins a relative path that came from the network, refusing anything that would leave
/// `root`. Windows drive letters and streams are refused on every system.
pub fn join_safe(root: &Path, relative: &str) -> anyhow::Result<PathBuf> {
    let mut path = root.to_path_buf();
    let mut parts = 0;
    for part in relative.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." || part.contains([':', '\0']) {
            anyhow::bail!("Caminho inseguro recusado: {relative}");
        }
        path.push(part);
        parts += 1;
    }
    if parts == 0 {
        anyhow::bail!("Caminho vazio recusado.");
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_folder_next_to_the_program_wins() {
        let folder = std::env::temp_dir().join(format!("eternal-portable-{}", std::process::id()));
        let program = folder.join("Eternal Launcher.exe");
        assert_eq!(portable(&program), None);
        std::fs::create_dir_all(folder.join("dados")).unwrap();
        assert_eq!(portable(&program), Some(folder.join("dados")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn network_paths_stay_inside() {
        let root = Path::new("base");
        assert_eq!(join_safe(root, "mods/a.jar").unwrap(), root.join("mods").join("a.jar"));
        for bad in ["../a", "a/../../b", "/etc/passwd", "C:/x", "C:\\x", "\\\\srv\\x", "", "a//b", "mods/a.jar:x"] {
            assert!(join_safe(root, bad).is_err(), "{bad}");
        }
    }
}
