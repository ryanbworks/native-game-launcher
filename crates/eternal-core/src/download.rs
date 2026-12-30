//! Downloads many files at once and only keeps the ones whose checksum matches.

use crate::hash::Checksum;
use crate::http;
use crate::journal;
use crate::task::Task;
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

static WORKERS: AtomicUsize = AtomicUsize::new(16);
const ATTEMPTS: usize = 3;

/// How many files are downloaded at the same time.
pub fn set_workers(count: u32) {
    WORKERS.store((count as usize).clamp(1, 64), Ordering::Relaxed);
}

#[derive(Clone, Debug)]
pub struct Download {
    /// Tried in order until one of them works.
    pub urls: Vec<String>,
    pub destination: PathBuf,
    pub checksum: Option<Checksum>,
    pub size: Option<u64>,
    pub executable: bool,
    /// Where the same file sits inside another game folder, such as `libraries/a/b.jar`.
    pub reuse: Option<String>,
}

impl Download {
    pub fn new(url: impl Into<String>, destination: PathBuf) -> Self {
        Self { urls: vec![url.into()], destination, checksum: None, size: None, executable: false, reuse: None }
    }

    /// Without `verify`, a file of the right size is trusted: it was checked when it was
    /// downloaded, and hashing thousands of files on every start would delay the game.
    fn present(&self, verify: bool) -> bool {
        let Ok(metadata) = self.destination.metadata() else { return false };
        if !metadata.is_file() || self.size.is_some_and(|size| size != metadata.len()) {
            return false;
        }
        match &self.checksum {
            Some(checksum) if verify || self.size.is_none() => checksum.matches_file(&self.destination),
            _ => metadata.len() > 0,
        }
    }

    fn partial(&self) -> PathBuf {
        let mut name = self.destination.as_os_str().to_owned();
        name.push(".part");
        name.into()
    }

    fn reuse_from(&self, roots: &[PathBuf]) -> bool {
        let (Some(relative), Some(checksum)) = (&self.reuse, &self.checksum) else { return false };
        roots.iter().any(|root| {
            let source = root.join(relative);
            source != self.destination
                && source.is_file()
                && checksum.matches_file(&source)
                && std::fs::copy(&source, self.partial()).is_ok()
                && std::fs::rename(self.partial(), &self.destination).is_ok()
        })
    }

    fn fetch(&self, url: &str, task: &Task, received: &dyn Fn(i64)) -> Result<()> {
        let response = http::agent().get(url).call().context("Sem resposta do servidor. Confira sua internet.")?;
        if !response.status().is_success() {
            bail!("O servidor respondeu com erro {} em {url}", response.status().as_u16());
        }
        let partial = self.partial();
        let mut counted = 0i64;
        let result = (|| -> Result<()> {
            let mut output = std::fs::File::create(&partial)?;
            let mut input = response.into_body().into_reader();
            let mut buffer = vec![0; 64 * 1024];
            loop {
                task.check()?;
                let read = input.read(&mut buffer).context("A conexão caiu no meio do download.")?;
                if read == 0 {
                    break;
                }
                output.write_all(&buffer[..read]).context("Não deu para gravar. Confira o espaço em disco.")?;
                counted += read as i64;
                received(read as i64);
            }
            output.flush()?;
            drop(output);
            if let Some(checksum) = &self.checksum
                && !checksum.matches_file(&partial)
            {
                bail!("{} chegou diferente do original.", self.name());
            }
            Ok(())
        })();
        if result.is_err() {
            received(-counted);
            let _ = std::fs::remove_file(&partial);
        }
        result?;
        std::fs::rename(&partial, &self.destination)?;
        Ok(())
    }

    fn name(&self) -> String {
        self.destination.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn run(&self, reuse: &[PathBuf], task: &Task, received: &dyn Fn(i64)) -> Result<()> {
        if let Some(parent) = self.destination.parent() {
            std::fs::create_dir_all(parent).context("Não deu para criar a pasta. Confira o espaço em disco.")?;
        }
        let started = Instant::now();
        if self.reuse_from(reuse) {
            log::trace!(target: "arquivos", "Copiado de outra pasta do Minecraft: {}", self.destination.display());
            received(self.size.unwrap_or(0) as i64);
        } else {
            let mut last = anyhow!("{} não tem endereço para baixar.", self.name());
            let done = (0..ATTEMPTS).any(|attempt| {
                if attempt > 0 && !task.is_cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(500 << attempt));
                }
                self.urls.iter().any(|url| {
                    if task.is_cancelled() {
                        return false;
                    }
                    let result = self.fetch(url, task, received);
                    match &result {
                        Ok(()) => {
                            let size = self.destination.metadata().map_or(0, |meta| meta.len());
                            let took = started.elapsed().as_millis();
                            log::trace!(target: "arquivos", "{url} → {}, {}, {took} ms", self.destination.display(), journal::size(size));
                        }
                        Err(_) if task.is_cancelled() => {}
                        Err(error) => {
                            log::warn!(target: "arquivos", "Tentativa {} de {ATTEMPTS} falhou em {url}: {error:#}", attempt + 1);
                        }
                    }
                    result.map_err(|error| last = error).is_ok()
                })
            });
            task.check()?;
            if !done {
                return Err(last.context(format!("Não foi possível baixar {}", self.name())));
            }
        }
        if self.executable {
            crate::platform::make_executable(&self.destination)?;
        }
        Ok(())
    }
}

/// Brings every file into place. `verify` hashes the ones already there again.
pub fn download_all(files: Vec<Download>, reuse: &[PathBuf], verify: bool, task: &Task) -> Result<usize> {
    task.check()?;
    let started = Instant::now();
    // Several names can point at the same object; each file is fetched once.
    let mut seen = HashSet::new();
    let files: Vec<_> = files.into_iter().filter(|file| seen.insert(file.destination.clone())).collect();
    let missing = Mutex::new(Vec::new());
    parallel(&files, task, |file| {
        if !file.present(verify) {
            missing.lock().unwrap().push(file.clone());
        }
        Ok(())
    })?;
    let missing = missing.into_inner().unwrap();
    // Files of unknown size count as one megabyte so the bar still moves.
    let total: u64 = missing.iter().map(|file| file.size.unwrap_or(1 << 20)).sum();
    let (all, lacking, checked) = (files.len(), missing.len(), started.elapsed().as_millis());
    let how = if verify { "soma de cada um" } else { "tamanho de cada um" };
    log::debug!(target: "arquivos", "{all} arquivos, {lacking} para baixar ({}); {how} conferido em {checked} ms", journal::size(total));
    if let [only] = &files[..] {
        log::debug!(target: "arquivos", "O arquivo é {}", only.destination.display());
    }
    let done = AtomicU64::new(0);
    parallel(&missing, task, |file| {
        file.run(reuse, task, &|bytes| {
            let before = done.fetch_add(bytes as u64, Ordering::Relaxed);
            task.advance(before.wrapping_add(bytes as u64), total);
        })
    })?;
    if lacking > 0 {
        let (bytes, seconds) = (done.load(Ordering::Relaxed), started.elapsed().as_secs_f64());
        let speed = journal::size((bytes as f64 / seconds.max(0.001)) as u64);
        log::info!(target: "arquivos", "{lacking} arquivos baixados: {} em {seconds:.1} s ({speed}/s)", journal::size(bytes));
    }
    Ok(lacking)
}

/// Runs `work` for every item on a few threads and stops at the first failure.
fn parallel<T: Sync>(items: &[T], task: &Task, work: impl Fn(&T) -> Result<()> + Sync) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failure = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.load(Ordering::Relaxed).min(items.len()) {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if task.is_cancelled() || failure.lock().unwrap().is_some() {
                        break;
                    }
                    if let Err(error) = work(item) {
                        failure.lock().unwrap().get_or_insert(error);
                    }
                }
            });
        }
    });
    task.check()?;
    failure.into_inner().unwrap().map_or(Ok(()), Err)
}

/// Extracts the entries `keep` accepts, never outside `destination`.
pub fn extract(archive: &Path, destination: &Path, keep: impl Fn(&str) -> bool) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).with_context(|| format!("{} está corrompido.", archive.display()))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let name = entry.name()?.into_owned();
        if entry.is_dir() || !keep(&name) {
            continue;
        }
        let target = crate::paths::join_safe(destination, &name)?;
        std::fs::create_dir_all(target.parent().unwrap_or(destination))?;
        std::io::copy(&mut entry, &mut std::fs::File::create(&target)?)?;
    }
    Ok(())
}

/// One entry of a zip or jar, or nothing when it is not there.
pub fn read_entry(archive: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(archive)?))
        .with_context(|| format!("{} está corrompido.", archive.display()))?;
    let Ok(mut entry) = zip.by_name(name.trim_start_matches('/')) else { return Ok(None) };
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}
