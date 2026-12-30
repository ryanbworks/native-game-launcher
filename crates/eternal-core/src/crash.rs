//! Why the game closed by itself, in words the player understands.

use crate::log_reader;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What appears in the log and what it means.
const SIGNS: [(&str, &str); 14] = [
    ("Could not reserve enough space", "O computador não tem a memória pedida. Diminua a memória do jogo."),
    ("java.lang.OutOfMemoryError", "Faltou memória. Aumente a memória do jogo ou tire alguns mods."),
    (
        "There is insufficient memory for the Java Runtime",
        "O computador ficou sem memória. Feche outros programas ou diminua a memória do jogo.",
    ),
    ("Unrecognized VM option", "O Java não conhece um dos argumentos extras. Confira em Configurações, Avançado."),
    ("Unrecognized option:", "O Java não conhece um dos argumentos extras. Confira em Configurações, Avançado."),
    ("Conflicting collector combinations", "Um dos argumentos extras do Java briga com os do jogo."),
    ("Error: Could not create the Java Virtual Machine", "O Java não aceitou os argumentos ou a memória pedida."),
    ("Some of your mods are incompatible", "Há mods que não combinam entre si ou com esta versão."),
    ("Incompatible mods found", "Há mods que não combinam entre si ou com esta versão."),
    ("Missing or unsupported mandatory dependencies", "Falta um mod que outro precisa, ou ele está na versão errada."),
    ("DuplicateModsFoundException", "O mesmo mod está na pasta duas vezes."),
    ("Pixel format not accelerated", "O driver de vídeo não abre o jogo. Atualize o driver da placa de vídeo."),
    ("The driver does not appear to support OpenGL", "O driver de vídeo não abre o jogo. Atualize o driver da placa de vídeo."),
    ("java.lang.UnsupportedClassVersionError", "Um mod foi feito para outra versão do Minecraft."),
];

/// How the files of the video drivers start: AMD, NVIDIA and Intel on Windows, then Linux.
const VIDEO_DRIVERS: [&str; 14] = [
    "amdvlk",
    "atio6axx",
    "amdxx",
    "atidxx",
    "nvoglv",
    "nvwgf",
    "igvk",
    "ig9icd",
    "ig11icd",
    "igxel",
    "libvulkan_",
    "libnvidia-",
    "libgallium",
    "radeonsi_dri",
];

/// The file the game or Java left about a crash, when there is one newer than `since`.
pub fn newest_report(game: &Path, since: SystemTime) -> Option<PathBuf> {
    let files = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let java = |path: &PathBuf| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("hs_err_pid"));
    files(game.join("crash-reports"))
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .chain(files(game.to_owned()).filter(java))
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .filter(|(time, _)| *time >= since)
        .max()
        .map(|(_, path)| path)
}

/// The file that brought Java down, from the first lines of its report:
/// `# Problematic frame:` and then `# C  [amdvlk64.dll+0x1cbb0d]`.
fn brought_down(java_report: &str) -> Option<String> {
    let frame = java_report.lines().skip_while(|line| !line.starts_with("# Problematic frame:")).nth(1)?;
    let file = frame.split_once('[')?.1.split(['+', ']']).next()?;
    let name = file.to_lowercase();
    if VIDEO_DRIVERS.iter().any(|driver| name.starts_with(driver)) {
        return Some(format!("O driver da placa de vídeo ({file}) falhou. Se repetir, atualize o driver."));
    }
    Some(format!("O arquivo {file} derrubou o jogo."))
}

/// `Description: Rendering screen` and the error below it.
fn described(report: &str) -> Option<String> {
    let mut lines = report.lines().skip_while(|line| !line.starts_with("Description:"));
    let what = lines.next()?.trim_start_matches("Description:").trim();
    let error = lines.map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    Some(format!("{what}: {error}").trim_end_matches(": ").chars().take(220).collect())
}

/// What the logs say about the end of the game.
pub fn explain(console: &str, report: Option<&str>) -> Option<String> {
    let known = SIGNS.iter().find(|(sign, _)| console.contains(sign) || report.is_some_and(|report| report.contains(sign)));
    known.map(|(_, meaning)| (*meaning).to_owned()).or_else(|| described(report?))
}

/// [`explain`] with the files of one game; also gives the crash report.
pub fn examine(game: &Path, console: &Path, since: SystemTime) -> (Option<String>, Option<PathBuf>) {
    let report = newest_report(game, since);
    if let Some(reason) = report.as_ref().and_then(|file| {
        let mut start = Vec::new();
        std::fs::File::open(file).ok()?.take(16 * 1024).read_to_end(&mut start).ok()?;
        brought_down(&String::from_utf8_lossy(&start))
    }) {
        return (Some(reason), report);
    }
    let text = report.as_ref().and_then(|file| log_reader::last_part(file).ok());
    let console = log_reader::last_part(console).unwrap_or_default();
    (explain(&console, text.as_deref()), report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_reason() {
        let report =
            "---- Minecraft Crash Report ----\nTime: x\nDescription: Rendering screen\n\njava.lang.NullPointerException: y\n\tat z\n";
        assert_eq!(explain("", Some(report)).unwrap(), "Rendering screen: java.lang.NullPointerException: y");
        assert!(
            explain("Unrecognized VM option 'XX'\nError: Could not create the Java Virtual Machine.", None)
                .unwrap()
                .contains("argumentos extras")
        );
        assert!(explain("java.lang.OutOfMemoryError: Java heap space", Some(report)).unwrap().contains("Faltou memória"));
        assert_eq!(explain("Stopping!", None), None);
    }

    #[test]
    fn finds_the_file_that_brought_java_down() {
        let report = |frame: &str| format!("#\n# Java VM: OpenJDK\n# Problematic frame:\n# {frame}\n#\n");
        assert!(brought_down(&report("C  [amdvlk64.dll+0x1cbb0d]")).unwrap().contains("placa de vídeo (amdvlk64.dll)"));
        assert_eq!(brought_down(&report("C  [discord-rpc.dll+0x10]")).unwrap(), "O arquivo discord-rpc.dll derrubou o jogo.");
        assert_eq!(brought_down(&report("j  a.b.c()V+1")), None);
        assert_eq!(brought_down("---- Minecraft Crash Report ----\nDescription: x\n"), None);
    }

    /// The reason is at the start of a report that can be bigger than what is read of the console.
    #[test]
    fn reads_the_start_of_the_report() {
        let folder = std::env::temp_dir().join(format!("eternal-crash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let rest = "0x0000 nvoglv64.dll\n".repeat(60_000);
        std::fs::write(folder.join("hs_err_pid1.log"), format!("# Problematic frame:\n# C  [atio6axx.dll+0x1]\n{rest}")).unwrap();
        let (reason, report) = examine(&folder, &folder.join("console.log"), SystemTime::UNIX_EPOCH);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(reason.unwrap().contains("atio6axx.dll"));
        assert!(report.unwrap().ends_with("hs_err_pid1.log"));
    }
}
