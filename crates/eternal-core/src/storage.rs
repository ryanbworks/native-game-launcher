//! How much space the launcher takes and how to get some of it back.

use crate::journal;
use crate::paths::Paths;
use anyhow::{Context, Result};
use std::path::Path;

/// Bytes of each part of the data folder.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub shared: u64,
    pub instances: u64,
    pub realms: u64,
    pub java: u64,
    pub temporary: u64,
    pub logs: u64,
    pub trash: u64,
    /// What is left on the disk.
    pub free: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.shared + self.instances + self.realms + self.java + self.temporary + self.logs + self.trash
    }
}

fn weigh(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            // Links are not followed: what they point at is somewhere else.
            Ok(meta) if meta.is_dir() => weigh(&entry.path()),
            // The list of a folder only learns the size of a file when it is closed, and the log
            // of this session never is.
            Ok(meta) if meta.is_file() && meta.len() == 0 => entry.path().metadata().map_or(0, |meta| meta.len()),
            Ok(meta) if meta.is_file() => meta.len(),
            _ => 0,
        })
        .sum()
}

pub fn measure(paths: &Paths) -> Usage {
    Usage {
        shared: weigh(&paths.shared()),
        instances: weigh(&paths.instances()),
        realms: weigh(&paths.data.join("games")),
        java: weigh(&paths.java()),
        temporary: weigh(&paths.downloads()) + weigh(&paths.cache().join("installer")),
        logs: weigh(&paths.logs()),
        trash: weigh(&paths.trash()),
        free: crate::platform::disk_space(&paths.data).map_or(0, |(free, _)| free),
    }
}

/// Deletes installers that were already used. OptiFine's files stay: without internet, the
/// installations that use them would not open.
pub fn clear_temporary(paths: &Paths) -> Result<()> {
    let before = weigh(&paths.downloads());
    for entry in std::fs::read_dir(paths.downloads()).into_iter().flatten().flatten() {
        if entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path()).context("Um dos arquivos está em uso.")?;
        }
    }
    let staging = paths.cache().join("installer");
    if staging.is_dir() {
        std::fs::remove_dir_all(staging).context("Um dos arquivos está em uso.")?;
    }
    log::info!(target: "arquivos", "Temporários apagados: {}", journal::size(before - weigh(&paths.downloads()).min(before)));
    Ok(())
}

/// Deletes for good the installations the player had removed, worlds included.
pub fn empty_trash(paths: &Paths) -> Result<()> {
    let trash = paths.trash();
    for entry in std::fs::read_dir(&trash).into_iter().flatten().flatten() {
        log::info!(target: "arquivos", "Apagando da lixeira: {}", entry.path().display());
    }
    if trash.is_dir() {
        std::fs::remove_dir_all(trash).context("Não deu para apagar tudo. Algum arquivo está em uso.")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn only_what_can_be_downloaded_again_goes_away() {
        let paths = scratch("storage");
        let optifine = paths.downloads().join("optifine/OptiFine.jar");
        for (file, size) in [
            (paths.downloads().join("forge-installer.jar"), 100),
            (paths.cache().join("installer/data/x.bin"), 50),
            (optifine.clone(), 30),
            (paths.trash().join("velha/minecraft/saves/Vila/level.dat"), 7),
            (paths.instances().join("nova/minecraft/saves/Vila/level.dat"), 9),
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, vec![0; size]).unwrap();
        }
        let usage = measure(&paths);
        assert_eq!((usage.temporary, usage.trash, usage.instances, usage.total()), (180, 7, 9, 196));
        clear_temporary(&paths).unwrap();
        assert!(optifine.is_file());
        assert_eq!(measure(&paths).temporary, 30);
        empty_trash(&paths).unwrap();
        empty_trash(&paths).unwrap();
        let usage = measure(&paths);
        assert_eq!((usage.trash, usage.instances), (0, 9));
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
