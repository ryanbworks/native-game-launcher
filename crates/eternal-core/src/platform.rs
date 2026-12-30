//! The few things that are not the same on every system.

use anyhow::{Context, Result};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The names Mojang uses for this system in version files.
pub struct System {
    /// `windows`, `linux` or `osx`.
    pub os: &'static str,
    /// `x86_64`, `arm64` or `x86`.
    pub arch: &'static str,
    /// The key in the Java runtime list.
    pub java_runtime: &'static str,
    /// What separates entries of a class path.
    pub path_separator: &'static str,
    /// File name of the Java that opens no console window.
    pub java_executable: &'static str,
}

pub const SYSTEM: System = System {
    os: if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    },
    arch: if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "x86_64"
    },
    java_runtime: if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-arm64"
    } else if cfg!(windows) {
        "windows-x64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "mac-os-arm64"
    } else if cfg!(target_os = "macos") {
        "mac-os"
    } else {
        "linux"
    },
    path_separator: if cfg!(windows) { ";" } else { ":" },
    java_executable: if cfg!(windows) { "java.exe" } else { "java" },
};

/// Physical memory in megabytes, or 0 when it cannot be read.
pub fn physical_memory_mb() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: the struct is plain data, and its size is set as the call requires.
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut status) != 0 {
                return status.ullTotalPhys / (1024 * 1024);
            }
        }
        0
    }
    #[cfg(not(windows))]
    {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        text.lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map_or(0, |kilobytes| kilobytes / 1024)
    }
}

/// A date and time on the player's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millisecond: u16,
}

impl std::fmt::Display for Moment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { year, month, day, hour, minute, second, millisecond } = self;
        write!(f, "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millisecond:03}")
    }
}

impl Moment {
    /// `2026-12-29-03-10-22`, which sorts by date and is valid in a file name.
    pub fn file_name(&self) -> String {
        let Self { year, month, day, hour, minute, second, .. } = self;
        format!("{year:04}-{month:02}-{day:02}-{hour:02}-{minute:02}-{second:02}")
    }

    /// The opposite of [`Moment::file_name`]; whatever comes after the seconds is ignored.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let bytes = name.as_bytes().get(..19)?;
        let shape = |(index, byte): (usize, &u8)| if [4, 7, 10, 13, 16].contains(&index) { *byte == b'-' } else { byte.is_ascii_digit() };
        if !bytes.iter().enumerate().all(shape) {
            return None;
        }
        let mut parts = name[..19].split('-').map(|part| part.parse().unwrap_or(0));
        let mut next = || parts.next().unwrap_or(0);
        Some(Self { year: next(), month: next(), day: next(), hour: next(), minute: next(), second: next(), millisecond: 0 })
    }

    /// `14:05`.
    pub fn clock(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// `Hoje`, `Ontem`, `28 dez` or, in another year, `28 dez 2025`.
    pub fn day_name(&self) -> String {
        let now = SystemTime::now();
        self.day_seen_from(local_time(now), local_time(now - Duration::from_secs(86_400)))
    }

    /// `ontem, 21:14`.
    pub fn friendly(&self) -> String {
        format!("{}, {}", self.day_name().to_lowercase(), self.clock())
    }

    fn day_seen_from(&self, today: Self, yesterday: Self) -> String {
        let day = |moment: &Self| (moment.year, moment.month, moment.day);
        if day(self) == day(&today) {
            return "Hoje".to_owned();
        }
        if day(self) == day(&yesterday) {
            return "Ontem".to_owned();
        }
        let name = crate::realms::friendly_date(&format!("{:04}-{:02}-{:02}", self.year, self.month, self.day));
        if self.year == today.year { name.trim_end_matches(&format!(" {}", self.year)).to_owned() } else { name }
    }
}

pub fn local_time(when: SystemTime) -> Moment {
    let since = when.duration_since(UNIX_EPOCH).unwrap_or_default();
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        // Windows counts from 1601, in steps of 100 nanoseconds.
        let ticks = (since.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
        let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        // SAFETY: plain data, read and written only during the calls.
        let time = unsafe {
            let (mut universal, mut local): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
            let known = FileTimeToSystemTime(&file, &mut universal) != 0;
            if known && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &universal, &mut local) != 0 { local } else { universal }
        };
        Moment {
            year: time.wYear,
            month: time.wMonth,
            day: time.wDay,
            hour: time.wHour,
            minute: time.wMinute,
            second: time.wSecond,
            millisecond: time.wMilliseconds,
        }
    }
    #[cfg(unix)]
    {
        let seconds = since.as_secs() as libc::time_t;
        // SAFETY: plain data, written by the call and read after it.
        let time = unsafe {
            let mut time: libc::tm = std::mem::zeroed();
            libc::localtime_r(&seconds, &mut time);
            time
        };
        Moment {
            year: (time.tm_year + 1900) as u16,
            month: (time.tm_mon + 1) as u16,
            day: time.tm_mday as u16,
            hour: time.tm_hour as u16,
            minute: time.tm_min as u16,
            second: time.tm_sec as u16,
            millisecond: since.subsec_millis() as u16,
        }
    }
}

/// Free and total space of the disk that holds `folder`, in bytes.
pub fn disk_space(folder: &Path) -> Option<(u64, u64)> {
    // The folder may not exist yet; the one above it is on the same disk.
    let folder = folder.ancestors().find(|folder| folder.is_dir())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let (mut free, mut total) = (0, 0);
        // SAFETY: the name ends in zero and everything outlives the call.
        let answered = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
        (answered != 0).then_some((free, total))
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
        // SAFETY: the name ends in zero, and the answer is only read when the call succeeds.
        unsafe {
            let mut disk: libc::statvfs = std::mem::zeroed();
            (libc::statvfs(name.as_ptr(), &mut disk) == 0)
                .then(|| (disk.f_bavail as u64 * disk.f_frsize as u64, disk.f_blocks as u64 * disk.f_frsize as u64))
        }
    }
}

/// A text from the part of the registry that describes the computer.
#[cfg(windows)]
fn registry(path: &str, name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let mut text = [0u16; 256];
    let mut bytes = size_of_val(&text) as u32;
    let (path, name) = (wide(path), wide(name));
    // SAFETY: the names end in zero and the size given is the one of the buffer.
    let answer = unsafe {
        let kind = std::ptr::null_mut();
        RegGetValueW(HKEY_LOCAL_MACHINE, path.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, kind, text.as_mut_ptr().cast(), &mut bytes)
    };
    let length = text.iter().position(|unit| *unit == 0)?;
    (answer == 0).then(|| String::from_utf16_lossy(&text[..length]).trim().to_owned()).filter(|text| !text.is_empty())
}

fn system_name() -> String {
    #[cfg(windows)]
    {
        let value = |name: &str| registry(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", name).unwrap_or_default();
        let build = value("CurrentBuild");
        // Windows 11 still calls itself Windows 10 there.
        let mut name = value("ProductName");
        if build.parse::<u32>().is_ok_and(|build| build >= 22_000) {
            name = name.replace("Windows 10", "Windows 11");
        }
        format!("{name} {} (compilação {build})", value("DisplayVersion"))
    }
    #[cfg(not(windows))]
    {
        let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let name = text.lines().find_map(|line| line.strip_prefix("PRETTY_NAME=")).unwrap_or("desconhecido");
        name.trim_matches('"').to_owned()
    }
}

fn processor_name() -> String {
    #[cfg(windows)]
    return registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default();
    #[cfg(not(windows))]
    {
        let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let name = text.lines().find_map(|line| line.strip_prefix("model name")).unwrap_or_default();
        name.trim_start_matches([' ', '\t', ':']).to_owned()
    }
}

/// The computer in a few lines, for the log.
pub fn describe(data: &Path) -> Vec<(&'static str, String)> {
    let threads = std::thread::available_parallelism().map_or(0, usize::from);
    let disk = disk_space(data).map_or("desconhecido".to_owned(), |(free, total)| {
        format!("{} livres de {}", crate::journal::size(free), crate::journal::size(total))
    });
    vec![
        ("Sistema", format!("{}, {}", system_name(), SYSTEM.arch)),
        ("Processador", format!("{}, {threads} linhas de execução", processor_name())),
        ("Memória", crate::journal::size(physical_memory_mb() << 20)),
        ("Disco", disk),
    ]
}

/// Encrypts a secret for this user of this computer. On Windows this is DPAPI, the same
/// as previous versions, so a saved session keeps working. Elsewhere the secret is only
/// encoded and [`write_private`] keeps the file readable by its owner alone.
pub fn seal(secret: &[u8]) -> Result<Vec<u8>> {
    #[cfg(windows)]
    return dpapi::protect(secret);
    #[cfg(not(windows))]
    Ok(secret.to_vec())
}

pub fn unseal(sealed: &[u8]) -> Result<Vec<u8>> {
    #[cfg(windows)]
    return dpapi::unprotect(sealed);
    #[cfg(not(windows))]
    Ok(sealed.to_vec())
}

#[cfg(windows)]
mod dpapi {
    use anyhow::{Result, bail};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

    fn input(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
    }

    /// Copies what Windows allocated, wipes it and gives it back.
    ///
    /// SAFETY: `blob` must come from a successful Crypt(Un)ProtectData call.
    unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(blob.pbData, blob.cbData as usize);
            let copy = bytes.to_vec();
            bytes.fill(0);
            LocalFree(blob.pbData.cast());
            copy
        }
    }

    pub fn protect(secret: &[u8]) -> Result<Vec<u8>> {
        let data = input(secret);
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: both blobs outlive the call and `out` is only read when it succeeds.
        unsafe {
            if CryptProtectData(&data, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                bail!("O Windows não conseguiu proteger a sessão.");
            }
            Ok(take(out))
        }
    }

    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>> {
        let data = input(sealed);
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: as above.
        unsafe {
            if CryptUnprotectData(&data, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out) == 0 {
                bail!("A sessão salva pertence a outro usuário do Windows.");
            }
            Ok(take(out))
        }
    }
}

/// Writes a file only its owner can read, replacing the previous one in a single step.
pub fn write_private(file: &Path, content: &[u8]) -> Result<()> {
    write_with(file, content, true)
}

/// Replaces a file in a single step, so a crash never leaves half of it behind.
pub fn write_atomic(file: &Path, content: &[u8]) -> Result<()> {
    write_with(file, content, false)
}

fn write_with(file: &Path, content: &[u8], private: bool) -> Result<()> {
    use std::io::Write;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = file.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = std::path::PathBuf::from(temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        // The mode only applies to a new file, so a leftover one must go first.
        let _ = std::fs::remove_file(&temporary);
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let written = options.open(&temporary).and_then(|mut output| {
        output.write_all(content)?;
        output.sync_all()
    });
    if let Err(error) = written.and_then(|()| std::fs::rename(&temporary, file)) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

/// Whether the player asked the system for less movement.
pub fn wants_less_motion() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut animations: i32 = 1;
        // SAFETY: this query writes one BOOL into the variable, which outlives the call.
        let answered = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animations).cast(), 0) };
        answered != 0 && animations == 0
    }
    #[cfg(not(windows))]
    false
}

pub fn make_executable(file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

/// A command that opens no console window of its own.
pub fn quiet_command(program: &Path) -> std::process::Command {
    command(program, false)
}

/// The same; with `ahead`, Windows serves it before the other programs.
pub fn command(program: &Path, ahead: bool) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | if ahead { ABOVE_NORMAL_PRIORITY_CLASS } else { 0 });
    }
    // Elsewhere, only the administrator may put a program ahead of the others.
    #[cfg(not(windows))]
    let _ = ahead;
    command
}

/// Sends a file to the system's recycle bin, from where the player can bring it back.
pub fn recycle(file: &Path) -> Result<()> {
    trash::delete(file).context("Não deu para mover o arquivo para a Lixeira. Feche o que estiver usando ele e tente de novo.")
}

/// Opens the folder where a file is, with the file selected where the system can do it.
pub fn reveal(file: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("explorer.exe");
        // Explorer reads its own command line and wants the quotes only around the path.
        command.raw_arg(format!("/select,\"{}\"", file.display())).spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    open_external(file.parent().unwrap_or(file).as_os_str())
}

/// Opens a folder or an https address with whatever the system uses for it.
pub fn open_external(target: &std::ffi::OsStr) -> Result<()> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(target).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_secret_comes_back() {
        let sealed = seal(b"token secreto").unwrap();
        assert_eq!(unseal(&sealed).unwrap(), b"token secreto");
        if cfg!(windows) {
            assert_ne!(sealed, b"token secreto");
        }
    }

    #[test]
    fn this_computer_has_memory() {
        assert!(physical_memory_mb() > 512);
    }

    #[test]
    fn this_computer_can_be_described() {
        let (free, total) = disk_space(&std::env::temp_dir().join("ainda/nao/existe")).unwrap();
        assert!(free > 0 && free <= total);
        for (name, value) in describe(&std::env::temp_dir()) {
            assert!(value.len() > 3 && !value.starts_with([' ', ',']), "{name}: {value}");
        }
        let now = local_time(SystemTime::now());
        assert!((2024..2100).contains(&now.year) && (1..=12).contains(&now.month) && (1..=31).contains(&now.day), "{now}");
        let later = local_time(SystemTime::now() + std::time::Duration::from_secs(86_400));
        assert!(later.file_name() > now.file_name());
    }
}
