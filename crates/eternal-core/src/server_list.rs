//! Keeps the group's server in the game's own list (`servers.dat`, an NBT file) without
//! touching anything else the player has there.

use crate::platform;
use anyhow::Result;
use std::path::Path;

const COMPOUND: u8 = 10;
const LIST: u8 = 9;
const STRING: u8 = 8;

/// Numbers and arrays keep their exact bytes, so what the game wrote is written back.
#[derive(Clone, Debug, PartialEq)]
enum Tag {
    Raw(u8, Vec<u8>),
    Text(Vec<u8>),
    List(u8, Vec<Tag>),
    Compound(Vec<(Vec<u8>, Tag)>),
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(count)?;
        self.0 = tail;
        Some(head)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }
    fn count(&mut self) -> Option<usize> {
        usize::try_from(i32::from_be_bytes(self.take(4)?.try_into().ok()?)).ok()
    }
    fn text(&mut self) -> Option<Vec<u8>> {
        let size = u16::from_be_bytes(self.take(2)?.try_into().ok()?);
        self.take(size.into()).map(<[u8]>::to_vec)
    }
    fn payload(&mut self, kind: u8, depth: u32) -> Option<Tag> {
        if depth > 64 {
            return None;
        }
        let fixed = |size| Some((size, false));
        let (size, array) = match kind {
            1 => fixed(1),
            2 => fixed(2),
            3 | 5 => fixed(4),
            4 | 6 => fixed(8),
            7 => Some((1, true)),
            11 => Some((4, true)),
            12 => Some((8, true)),
            STRING => return self.text().map(Tag::Text),
            LIST => {
                let kind = self.byte()?;
                let count = self.count()?;
                return (0..count).map(|_| self.payload(kind, depth + 1)).collect::<Option<_>>().map(|items| Tag::List(kind, items));
            }
            COMPOUND => {
                let mut entries = Vec::new();
                loop {
                    match self.byte()? {
                        0 => return Some(Tag::Compound(entries)),
                        kind => {
                            let name = self.text()?;
                            entries.push((name, self.payload(kind, depth + 1)?));
                        }
                    }
                }
            }
            _ => None,
        }?;
        if array {
            let whole = self.0;
            let count = self.count()?;
            self.take(count.checked_mul(size)?)?;
            return Some(Tag::Raw(kind, whole[..whole.len() - self.0.len()].to_vec()));
        }
        self.take(size).map(|bytes| Tag::Raw(kind, bytes.to_vec()))
    }
}

impl Tag {
    fn kind(&self) -> u8 {
        match self {
            Self::Raw(kind, _) => *kind,
            Self::Text(_) => STRING,
            Self::List(..) => LIST,
            Self::Compound(_) => COMPOUND,
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Raw(_, bytes) => out.extend(bytes),
            Self::Text(text) => write_text(out, text),
            Self::List(kind, items) => {
                out.push(*kind);
                out.extend((items.len() as u32).to_be_bytes());
                items.iter().for_each(|item| item.write(out));
            }
            Self::Compound(entries) => {
                for (name, tag) in entries {
                    out.push(tag.kind());
                    write_text(out, name);
                    tag.write(out);
                }
                out.push(0);
            }
        }
    }
}

fn write_text(out: &mut Vec<u8>, text: &[u8]) {
    out.extend((text.len() as u16).to_be_bytes());
    out.extend(text);
}

/// The host of `host`, `host:port`, in lowercase.
fn host(address: &[u8]) -> String {
    let text = String::from_utf8_lossy(address).to_lowercase();
    text.split(':').next().unwrap_or_default().to_owned()
}

/// The new content of the file, or nothing when it is not a list this code understands.
/// Addresses under `retired` move to `address`, because that domain no longer answers.
fn merge(current: &[u8], name: &str, address: &str, retired: &str) -> Option<Vec<u8>> {
    let (root_name, mut root) = if current.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let mut reader = Reader(current);
        let (COMPOUND, root_name) = (reader.byte()?, reader.text()?) else { return None };
        let Tag::Compound(root) = reader.payload(COMPOUND, 0)? else { return None };
        reader.0.is_empty().then_some((root_name, root))?
    };
    if !root.iter().any(|(name, _)| name == b"servers") {
        root.push((b"servers".to_vec(), Tag::List(COMPOUND, Vec::new())));
    }
    let Tag::List(kind, servers) = &mut root.iter_mut().find(|(name, _)| name == b"servers")?.1 else { return None };
    if *kind != COMPOUND && !servers.is_empty() {
        return None;
    }
    *kind = COMPOUND;
    let mut present = false;
    for server in servers.iter_mut() {
        let Tag::Compound(entries) = server else { return None };
        if let Some((_, Tag::Text(ip))) = entries.iter_mut().find(|(name, _)| name == b"ip") {
            let current = host(ip);
            if current == retired || current.ends_with(&format!(".{retired}")) {
                *ip = address.as_bytes().to_vec();
            }
            present |= host(ip) == address.to_lowercase();
        }
    }
    if !present {
        let entry = [("name", name), ("ip", address)].map(|(key, value)| (key.as_bytes().to_vec(), Tag::Text(value.as_bytes().to_vec())));
        servers.insert(0, Tag::Compound(entry.into()));
    }
    let mut out = vec![COMPOUND];
    write_text(&mut out, &root_name);
    Tag::Compound(root).write(&mut out);
    Some(out)
}

pub fn ensure(game: &Path, name: &str, address: &str, retired: &str) -> Result<()> {
    let file = game.join("servers.dat");
    let current = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    match merge(&current, name, address, retired) {
        Some(merged) if merged != current => platform::write_atomic(&file, &merged),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_the_server_once_and_first() {
        let one = merge(b"", "Eternal Realms", "mc.exemplo.dev", "antigo.cloud").unwrap();
        assert_eq!(merge(&one, "Eternal Realms", "mc.exemplo.dev", "antigo.cloud").unwrap(), one);
        let two = merge(&one, "Outro", "outro.dev", "antigo.cloud").unwrap();
        let position = |text: &[u8]| two.windows(text.len()).position(|window| window == text).unwrap();
        assert!(position(b"outro.dev") < position(b"mc.exemplo.dev"));
    }

    #[test]
    fn an_old_address_follows_the_group() {
        let old = merge(b"", "Meu nome", "mc.antigo.cloud:25565", "nada").unwrap();
        let new = merge(&old, "Eternal Realms", "mc.exemplo.dev", "antigo.cloud").unwrap();
        let text = String::from_utf8_lossy(&new);
        assert!(text.contains("Meu nome") && text.contains("mc.exemplo.dev"));
        assert!(!text.contains("antigo.cloud") && !text.contains("Eternal Realms"));
    }

    #[test]
    fn a_file_it_does_not_understand_is_left_alone() {
        assert!(merge(b"\x0a\x00\x00\x09", "a", "b", "c").is_none());
        assert!(merge(b"texto", "a", "b", "c").is_none());
        // A list that claims more entries than the file has.
        assert!(merge(b"\x0a\x00\x00\x09\x00\x07servers\x0a\x7f\xff\xff\xff", "a", "b", "c").is_none());
    }
}
