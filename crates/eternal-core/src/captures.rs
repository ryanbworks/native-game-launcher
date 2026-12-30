//! The pictures taken with F2 and the gallery the group shares.

use crate::account::valid_nickname;
use crate::http::{self, Request, Response};
use crate::paths::Paths;
use crate::platform;
use crate::realms::friendly_date;
use crate::state;
use anyhow::{Context, Result, bail};
use image::{DynamicImage, RgbImage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const GALLERY: &str = "https://eternal.ryanbarreto.dev/api/gallery/photos";
/// The server refuses anything larger.
const LARGEST: usize = 3 * 1024 * 1024;

/// One picture in the `screenshots` folder of a game.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub file: PathBuf,
    pub size: u64,
    /// Seconds since 1970.
    pub taken: u64,
}

impl Capture {
    /// How the list of shared pictures recognizes this one, in the format of previous versions.
    fn key(&self) -> String {
        format!("{}|{}", self.file.file_name().unwrap_or_default().to_string_lossy(), self.size)
    }
}

/// The pictures of a game, the newest first.
pub fn list(game: &Path) -> Vec<Capture> {
    let mut list: Vec<_> = std::fs::read_dir(game.join("screenshots"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.path();
            let kind = file.extension()?.to_string_lossy().to_lowercase();
            let about = entry.metadata().ok().filter(|about| about.is_file() && matches!(kind.as_str(), "png" | "jpg" | "jpeg"))?;
            let taken = about.modified().ok()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            Some(Capture { file, size: about.len(), taken })
        })
        .collect();
    list.sort_by(|a, b| b.taken.cmp(&a.taken).then_with(|| b.file.cmp(&a.file)));
    list
}

/// `13 nov 2026, 21:04` on the player's clock.
pub fn friendly_time(seconds: u64) -> String {
    let moment = platform::local_time(UNIX_EPOCH + Duration::from_secs(seconds));
    let day = friendly_date(&format!("{}-{:02}-{:02}", moment.year, moment.month, moment.day));
    format!("{day}, {:02}:{:02}", moment.hour, moment.minute)
}

/// Opens a picture no larger than `width` × `height`, keeping its shape.
pub fn open(file: &Path, width: u32, height: u32) -> Result<RgbImage> {
    decode(&std::fs::read(file)?, width, height)
}

pub fn decode(bytes: &[u8], width: u32, height: u32) -> Result<RgbImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    // A picture made to fill the memory is refused before being opened.
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(16_384), Some(16_384));
    reader.limits(limits);
    let picture = reader.decode().context("Não deu para abrir esta captura.")?;
    Ok(fit(&picture, width, height).into_rgb8())
}

fn fit(picture: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    if picture.width() <= width && picture.height() <= height { picture.clone() } else { picture.thumbnail(width, height) }
}

// ---- The group's gallery ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Photo {
    pub id: String,
    /// The nickname of who shared it.
    pub name: String,
    #[serde(default)]
    pub created: u64,
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn photos() -> Result<Vec<Photo>> {
    #[derive(Deserialize)]
    struct Answer {
        photos: Vec<Photo>,
    }
    let mut photos = http::get_json::<Answer>(&format!("{GALLERY}?limit=120"))?.photos;
    photos.retain(|photo| valid_id(&photo.id) && valid_nickname(&photo.name));
    Ok(photos)
}

/// The bytes of a picture of the group, small for the list or whole.
pub fn photo(id: &str, whole: bool) -> Result<Vec<u8>> {
    if !valid_id(id) {
        bail!("Captura desconhecida.");
    }
    http::get(&format!("{GALLERY}/{id}/{}", if whole { "full" } else { "thumb" }))
}

/// A picture this computer shared; the token is what allows taking it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub id: String,
    token: String,
    source: String,
}

/// Where previous versions keep the same list.
const SENT: &str = "galleryShared";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentList(Vec<Sent>);

impl SentList {
    pub fn load(paths: &Paths) -> Self {
        let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
        let list = state::read(paths, SENT).unwrap_or_default();
        let read = |entry: &Value| Sent { id: text(entry, "id"), token: text(entry, "token"), source: text(entry, "source") };
        Self(list.as_array().into_iter().flatten().map(read).filter(|sent| valid_id(&sent.id) && !sent.token.is_empty()).collect())
    }
    fn save(&self, paths: &Paths) -> Result<()> {
        let list = self.0.iter().map(|sent| json!({"id": sent.id, "token": sent.token, "source": sent.source}));
        state::write(paths, SENT, list.collect())
    }
    pub fn has(&self, capture: &Capture) -> bool {
        let key = capture.key();
        self.0.iter().any(|sent| sent.source == key)
    }
    pub fn owns(&self, id: &str) -> bool {
        self.0.iter().any(|sent| sent.id == id)
    }
}

/// Four bytes with the size of the small picture, the small picture and the whole one.
fn body(small: &[u8], whole: &[u8]) -> Vec<u8> {
    let mut body = (small.len() as u32).to_be_bytes().to_vec();
    body.extend_from_slice(small);
    body.extend_from_slice(whole);
    body
}

fn jpeg(picture: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    picture.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality))?;
    Ok(bytes)
}

/// Prepares both sizes the server keeps.
fn prepare(file: &Path) -> Result<Vec<u8>> {
    let picture = DynamicImage::from(open(file, 1920, 1080)?);
    let small = picture.resize_to_fill(416, 234, image::imageops::FilterType::Triangle);
    for quality in [88, 80, 70, 60] {
        let whole = jpeg(&picture, quality)?;
        if whole.len() <= LARGEST {
            return Ok(body(&jpeg(&small, 82)?, &whole));
        }
    }
    bail!("Esta captura é grande demais para a galeria.")
}

/// Shows a picture to the whole group. True when somebody still has to approve it.
pub fn share(paths: &Paths, capture: &Capture, nickname: &str) -> Result<bool> {
    if !valid_nickname(nickname) {
        bail!("Escolha quem você é antes de compartilhar.");
    }
    let body = prepare(&capture.file)?;
    let request = Request { body: Some(("application/octet-stream", &body)), ..Request::default() };
    let response = http::send("POST", &format!("{GALLERY}?name={nickname}"), request)?;
    let sent = accepted(&response, capture)?;
    let pending = response.json::<Value>()?["pending"] == true;
    let mut list = SentList::load(paths);
    list.0.push(sent);
    list.save(paths)?;
    log::info!(target: "arquivos", "Captura compartilhada com o grupo: {}", capture.file.display());
    Ok(pending)
}

fn accepted(response: &Response, capture: &Capture) -> Result<Sent> {
    match response.status {
        200..300 => {}
        400 | 415 => bail!("O servidor não aceitou esta captura."),
        413 => bail!("Esta captura é grande demais para a galeria."),
        429 => bail!("Você já compartilhou bastante hoje. Tente de novo amanhã."),
        status => bail!("A galeria respondeu com erro {status}. Tente mais tarde."),
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        id: String,
        delete_token: String,
    }
    let answer: Answer = response.json()?;
    if !valid_id(&answer.id) {
        bail!("A galeria respondeu de um jeito inesperado.");
    }
    Ok(Sent { id: answer.id, token: answer.delete_token, source: capture.key() })
}

/// Takes back a picture this computer shared.
pub fn unshare(paths: &Paths, id: &str) -> Result<()> {
    let mut list = SentList::load(paths);
    let sent = list.0.iter().find(|sent| sent.id == id).context("Esta captura não foi compartilhada por este computador.")?;
    let response = http::post_json(&format!("{GALLERY}/{id}/delete"), &json!({"token": sent.token}))?;
    if !response.ok() && response.status != 404 {
        bail!("Não deu para tirar a captura da galeria agora. Tente de novo.");
    }
    list.0.retain(|sent| sent.id != id);
    list.save(paths)
}

/// Tells who takes care of the gallery that a picture should not be there.
pub fn report(id: &str) -> Result<()> {
    if !valid_id(id) || !http::post_json(&format!("{GALLERY}/{id}/report"), &json!({}))?.ok() {
        bail!("Não deu para enviar a denúncia agora. Tente de novo.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn finds_and_prepares_pictures() {
        let folder = scratch("captures").data;
        let pictures = folder.join("screenshots");
        std::fs::create_dir_all(&pictures).unwrap();
        let picture = RgbImage::from_fn(2560, 1440, |x, y| image::Rgb([x as u8, y as u8, 90]));
        picture.save(pictures.join("2026-12-29_03.10.22.png")).unwrap();
        std::fs::write(pictures.join("notas.txt"), "x").unwrap();
        let list = list(&folder);
        assert_eq!(list.len(), 1);
        assert_eq!(open(&list[0].file, 640, 360).unwrap().dimensions(), (640, 360));

        // The same check the server makes: sizes first, then two JPEG files.
        let body = prepare(&list[0].file).unwrap();
        let small = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize;
        assert!(small <= 256 * 1024 && body.len() - 4 - small <= LARGEST);
        assert_eq!(decode(&body[4..4 + small], 4096, 4096).unwrap().dimensions(), (416, 234));
        assert_eq!(decode(&body[4 + small..], 4096, 4096).unwrap().dimensions(), (1920, 1080));
        assert!(decode(b"nada", 10, 10).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn remembers_what_was_shared() {
        let paths = scratch("shared");
        // As the previous launcher writes it.
        let saved = json!([{"id": "0123456789abcdef", "token": "t", "source": "a.png|10"}, {"id": "ruim", "token": "t", "source": ""}]);
        state::write(&paths, SENT, saved).unwrap();
        let mut list = SentList::load(&paths);
        assert_eq!(list.0.len(), 1);
        assert!(list.has(&Capture { file: "pasta/a.png".into(), size: 10, taken: 0 }) && list.owns("0123456789abcdef"));
        assert!(!list.has(&Capture { file: "pasta/a.png".into(), size: 11, taken: 0 }));
        list.0.clear();
        list.save(&paths).unwrap();
        assert_eq!(SentList::load(&paths), SentList::default());
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn explains_what_the_gallery_refuses() {
        let capture = Capture { file: "a.png".into(), size: 1, taken: 0 };
        let answer = |status, body: &str| accepted(&Response { status, body: body.into() }, &capture);
        assert!(answer(429, "").unwrap_err().to_string().contains("amanhã"));
        assert_eq!(answer(200, r#"{"id": "0123456789abcdef", "deleteToken": "x"}"#).unwrap().source, "a.png|1");
        assert!(answer(200, r#"{"id": "../x", "deleteToken": "x"}"#).is_err());
    }
}
