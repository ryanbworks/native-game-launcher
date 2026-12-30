use anyhow::Result;
use sha1::Digest;
use std::io::Read;
use std::path::Path;

/// The expected checksum of a file, in lowercase hexadecimal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checksum {
    Sha1(String),
    Sha256(String),
    Sha512(String),
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn digest<D: Digest>(mut input: impl Read) -> std::io::Result<String> {
    let mut hasher = D::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match input.read(&mut buffer)? {
            0 => return Ok(hex(&hasher.finalize())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

impl Checksum {
    pub fn matches(&self, input: impl Read) -> std::io::Result<bool> {
        let (actual, expected) = match self {
            Self::Sha1(expected) => (digest::<sha1::Sha1>(input)?, expected),
            Self::Sha256(expected) => (digest::<sha2::Sha256>(input)?, expected),
            Self::Sha512(expected) => (digest::<sha2::Sha512>(input)?, expected),
        };
        Ok(actual.eq_ignore_ascii_case(expected))
    }

    pub fn matches_file(&self, file: &Path) -> bool {
        std::fs::File::open(file).and_then(|input| self.matches(input)).unwrap_or(false)
    }
}

pub fn sha1_file(file: &Path) -> Result<String> {
    Ok(digest::<sha1::Sha1>(std::fs::File::open(file)?)?)
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&sha2::Sha256::digest(bytes))
}

pub fn md5(bytes: &[u8]) -> [u8; 16] {
    md5::Md5::digest(bytes).into()
}
