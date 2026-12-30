//! Skins: the gallery kept on this computer, what each account wears and the ones the group
//! shows. A server keeps the skin of a Conta Eternal or Microsoft; a nickname has no server,
//! so its skin comes from [`crate::local_skin`] while the game is open.

use crate::account::{Account, base_url, valid_nickname};
use crate::hash;
use crate::http::{self, Request, Response};
use crate::paths::Paths;
use crate::platform;
use crate::state;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

const SITE: &str = "https://eternal.ryanbarreto.dev";
const MOJANG_SESSIONS: &str = "https://sessionserver.mojang.com";
const MOJANG_SERVICES: &str = "https://api.minecraftservices.com";
const MOJANG_TEXTURES: &str = "https://textures.minecraft.net/texture/";
/// The side of a skin, in pixels.
pub const SIDE: usize = 64;
/// How long the skins of the group are good for before the server is asked again, in seconds.
const FRESH: u64 = 6 * 3600;
/// Nothing that is really a skin gets near this.
const LARGEST: usize = 512 * 1024;

#[derive(Clone, PartialEq)]
pub struct Skin {
    pub name: String,
    /// Where it is in the gallery, or nothing for one that is only being looked at.
    pub file: Option<PathBuf>,
    /// The file as it came, which is what goes to a server.
    pub png: Arc<[u8]>,
    /// 64 × 64 in RGBA, with the changes the game makes to old skins.
    pub pixels: Arc<[u8]>,
    /// Arms three pixels wide instead of four.
    pub slim: bool,
}

impl std::fmt::Debug for Skin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Skin({}, {})", self.name, if self.slim { "braços finos" } else { "braços clássicos" })
    }
}

impl Skin {
    pub fn read(name: &str, png: Vec<u8>) -> Result<Self> {
        if png.len() > LARGEST {
            bail!("Este arquivo é grande demais para uma skin.");
        }
        let image =
            image::load_from_memory_with_format(&png, image::ImageFormat::Png).map_err(|_| anyhow!("A skin precisa ser um PNG."))?;
        let (width, height) = (image.width(), image.height());
        if width != 64 || !matches!(height, 32 | 64) {
            bail!("A skin precisa ter 64 × 64 pixels, ou 64 × 32 no formato antigo. Esta tem {width} × {height}.");
        }
        let mut pixels = image.to_rgba8().into_raw();
        let old = height == 32;
        // Slim arms leave the last two columns of the front and the back unused.
        let slim = !old && (20..32).all(|y| [54, 55].iter().all(|x| pixels[(y * SIDE + x) * 4 + 3] == 0));
        as_the_game_sees(&mut pixels, old);
        Ok(Self { name: name.to_owned(), file: None, png: png.into(), pixels: pixels.into(), slim })
    }

    /// Two skins that look the same are the same one, however the file was saved.
    pub fn same(&self, other: &Self) -> bool {
        self.pixels == other.pixels
    }

    /// The name of its file in the gallery.
    fn file_name(&self) -> Option<String> {
        Some(self.file.as_ref()?.file_name()?.to_string_lossy().into_owned())
    }

    /// Unique to the picture; the game uses it to know whether it already has this one.
    pub fn fingerprint(&self) -> String {
        hash::sha256(&self.png)
    }
}

/// Old skins have one arm and one leg; the game copies them, mirrored, to the other side. It
/// also ignores holes in the body and a hat that is one solid block.
fn as_the_game_sees(pixels: &mut Vec<u8>, old: bool) {
    pixels.resize(SIDE * SIDE * 4, 0);
    let at = |x: usize, y: usize| (y * SIDE + x) * 4;
    if old {
        // Where each piece is, how far it goes and its size.
        const PIECES: [(usize, usize, isize, usize, usize, usize); 12] = [
            (4, 16, 16, 32, 4, 4),
            (8, 16, 16, 32, 4, 4),
            (0, 20, 24, 32, 4, 12),
            (4, 20, 16, 32, 4, 12),
            (8, 20, 8, 32, 4, 12),
            (12, 20, 16, 32, 4, 12),
            (44, 16, -8, 32, 4, 4),
            (48, 16, -8, 32, 4, 4),
            (40, 20, 0, 32, 4, 12),
            (44, 20, -8, 32, 4, 12),
            (48, 20, -16, 32, 4, 12),
            (52, 20, -8, 32, 4, 12),
        ];
        for (left, top, right_by, down_by, width, height) in PIECES {
            for y in 0..height {
                for x in 0..width {
                    let from = at(left + x, top + y);
                    let to = at((left as isize + right_by) as usize + width - 1 - x, top + down_by + y);
                    pixels.copy_within(from..from + 4, to);
                }
            }
        }
        let hat = || (0..32).flat_map(|y| (32..64).map(move |x| (x, y)));
        if hat().all(|(x, y)| pixels[at(x, y) + 3] >= 128) {
            hat().for_each(|(x, y)| pixels[at(x, y) + 3] = 0);
        }
    }
    for (left, top, right, bottom) in [(0, 0, 32, 16), (0, 16, 64, 32), (16, 48, 48, 64)] {
        for y in top..bottom {
            for x in left..right {
                pixels[at(x, y) + 3] = 255;
            }
        }
    }
}

// ---- The gallery ------------------------------------------------------------------------

/// Every skin the player keeps, by name. Files that are not skins are left out.
pub fn gallery(paths: &Paths) -> Vec<Skin> {
    let mut skins: Vec<_> =
        std::fs::read_dir(paths.skins()).into_iter().flatten().flatten().filter_map(|entry| open(paths, &entry.path()).ok()).collect();
    skins.sort_by_key(|skin| skin.name.to_lowercase());
    skins
}

fn open(paths: &Paths, file: &Path) -> Result<Skin> {
    if !file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("png")) || file.metadata()?.len() > LARGEST as u64 {
        bail!("Este arquivo não é uma skin.");
    }
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut skin = Skin::read(&name, std::fs::read(file)?)?;
    skin.file = Some(file.to_owned());
    if let Some(slim) = arms(paths).get(skin.file_name().unwrap_or_default()).and_then(Value::as_bool) {
        skin.slim = slim;
    }
    Ok(skin)
}

/// The kind of arms the player chose, when it is not the one the picture suggests.
const ARMS: &str = "skinArms";

fn arms(paths: &Paths) -> Value {
    state::read(paths, ARMS).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

pub fn set_arms(paths: &Paths, skin: &Skin, slim: bool) -> Result<()> {
    let Some(file) = skin.file_name() else { return Ok(()) };
    let mut arms = arms(paths);
    arms[file] = slim.into();
    state::write(paths, ARMS, arms)
}

/// Puts a copy in the gallery. One that is already there is not repeated.
pub fn keep(paths: &Paths, skin: &Skin) -> Result<Skin> {
    if let Some(own) = gallery(paths).into_iter().find(|own| own.same(skin)) {
        return Ok(own);
    }
    let name: String = skin.name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(40).collect();
    let name = Some(name.trim_matches([' ', '.'])).filter(|name| !name.is_empty()).unwrap_or("Skin");
    std::fs::create_dir_all(paths.skins())?;
    let file = (1..1000)
        .map(|count| paths.skins().join(if count == 1 { format!("{name}.png") } else { format!("{name} ({count}).png") }))
        .find(|file| !file.exists())
        .context("Há skins demais com este nome.")?;
    platform::write_atomic(&file, &skin.png).context("Não deu para guardar a skin.")?;
    let kept = Skin { name: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(), file: Some(file), ..skin.clone() };
    set_arms(paths, &kept, skin.slim)?;
    log::info!(target: "conta", "Skin guardada na galeria: {}", kept.name);
    Ok(kept)
}

/// Reads a file from anywhere in the computer and keeps it.
pub fn keep_file(paths: &Paths, file: &Path) -> Result<Skin> {
    if file.metadata()?.len() > LARGEST as u64 {
        bail!("Este arquivo é grande demais para uma skin.");
    }
    keep(paths, &Skin::read(&file.file_stem().unwrap_or_default().to_string_lossy(), std::fs::read(file)?)?)
}

/// Sends the file to the system's recycle bin.
pub fn discard(paths: &Paths, skin: &Skin) -> Result<()> {
    let Some(file) = &skin.file else { return Ok(()) };
    platform::recycle(file)?;
    log::info!(target: "conta", "Skin removida da galeria: {}", skin.name);
    undress(paths, skin)?;
    let mut arms = arms(paths);
    if let Some(list) = arms.as_object_mut() {
        list.shift_remove(&skin.file_name().unwrap_or_default());
    }
    state::write(paths, ARMS, arms)
}

// ---- What an account wears ----------------------------------------------------------------

/// The file in the gallery that each nickname wears.
const NICKNAMES: &str = "nicknameSkins";

fn nicknames(paths: &Paths) -> Map<String, Value> {
    match state::read(paths, NICKNAMES) {
        Some(Value::Object(nicknames)) => nicknames,
        _ => Map::new(),
    }
}

pub fn of_nickname(paths: &Paths, nickname: &str) -> Option<Skin> {
    let nicknames = nicknames(paths);
    let file = nicknames.get(nickname)?.as_str().filter(|file| !file.contains(['/', '\\']))?;
    open(paths, &paths.skins().join(file)).ok()
}

fn dress_nickname(paths: &Paths, nickname: &str, file: Option<String>) -> Result<()> {
    let mut nicknames = nicknames(paths);
    match file {
        Some(file) => nicknames.insert(nickname.to_owned(), file.into()),
        None => nicknames.shift_remove(nickname),
    };
    state::write(paths, NICKNAMES, nicknames.into())
}

/// No nickname wears it any more: another skin may get the same file name later.
fn undress(paths: &Paths, skin: &Skin) -> Result<()> {
    let (mut nicknames, file) = (nicknames(paths), skin.file_name().unwrap_or_default());
    nicknames.retain(|_, worn| *worn != file.as_str());
    state::write(paths, NICKNAMES, nicknames.into())
}

/// Before there were several accounts, one skin served every nickname.
pub(crate) fn adopt(paths: &Paths, account: &Account) -> Result<()> {
    const ONLY: &str = "nicknameSkin";
    let Account::Nickname(name) = account else { return Ok(()) };
    let Some(Value::String(file)) = state::read(paths, ONLY) else { return Ok(()) };
    dress_nickname(paths, name, Some(file))?;
    state::write(paths, ONLY, Value::Null)
}

/// What the account wears now; nothing means the game's own skin.
pub fn current(paths: &Paths, account: &Account) -> Result<Option<Skin>> {
    match account {
        Account::Nickname(name) => Ok(of_nickname(paths, name)),
        Account::Eternal(session) => of_eternal(&session.uuid),
        Account::Microsoft(session) => of_original(&session.uuid),
    }
}

/// Changes the skin, returning what is worn from now on.
pub fn wear(paths: &Paths, account: &Account, skin: &Skin) -> Result<Skin> {
    let mut skin = skin.clone();
    let account = &working(paths, account)?;
    let address = match account {
        Account::Nickname(name) => {
            // It has to stay on the computer: the game asks for it every time.
            let slim = skin.slim;
            skin = keep(paths, &skin)?;
            set_arms(paths, &skin, slim)?;
            skin.slim = slim;
            dress_nickname(paths, name, skin.file_name())?;
            log::info!(target: "conta", "{skin:?} em uso com o nickname {name}");
            return Ok(skin);
        }
        Account::Eternal(_) => format!("{}/services/minecraft/profile/skins", base_url()),
        Account::Microsoft(_) => format!("{MOJANG_SERVICES}/minecraft/profile/skins"),
    };
    let boundary = format!("EternalSkin{}", &skin.fingerprint()[..24]);
    let kind = format!("multipart/form-data; boundary={boundary}");
    let request = Request { bearer: token(account), body: Some((&kind, &form(&boundary, &skin))), ..Request::default() };
    changed(&http::send("POST", &address, request)?)?;
    forget_worn(paths, account.name());
    log::info!(target: "conta", "{skin:?} em uso na {}", account.kind());
    Ok(skin)
}

/// Goes back to the game's own skin.
pub fn take_off(paths: &Paths, account: &Account) -> Result<()> {
    let account = &working(paths, account)?;
    let address = match account {
        Account::Nickname(name) => return dress_nickname(paths, name, None),
        Account::Eternal(_) => format!("{}/services/minecraft/profile/skins/active", base_url()),
        Account::Microsoft(_) => format!("{MOJANG_SERVICES}/minecraft/profile/skins/active"),
    };
    changed(&http::send("DELETE", &address, Request { bearer: token(account), ..Request::default() })?)?;
    forget_worn(paths, account.name());
    log::info!(target: "conta", "Skin padrão de volta na {}", account.kind());
    Ok(())
}

/// An account kept for days needs its session renewed before the server accepts a change.
fn working(paths: &Paths, account: &Account) -> Result<Account> {
    account.renewed(paths)?.context("O servidor de contas não respondeu. Tente de novo.")
}

fn token(account: &Account) -> Option<&str> {
    match account {
        Account::Nickname(_) => None,
        Account::Eternal(session) => Some(&session.access_token),
        Account::Microsoft(session) => Some(&session.access_token),
    }
}

fn changed(response: &Response) -> Result<()> {
    match response.status {
        200..300 => Ok(()),
        400 => bail!("O servidor recusou esta skin. Confira se é uma skin de Minecraft."),
        401 | 403 => bail!("Sua sessão expirou. Entre de novo para trocar a skin."),
        429 => bail!("Muitas trocas seguidas. Espere um pouco e tente de novo."),
        _ => bail!("Não deu para trocar a skin agora. Tente de novo."),
    }
}

/// The form both servers expect.
fn form(boundary: &str, skin: &Skin) -> Vec<u8> {
    let model = if skin.slim { "slim" } else { "classic" };
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{model}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(&skin.png);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    body
}

// ---- Other people's -----------------------------------------------------------------------

/// The address and the kind of arms inside a player's profile; nothing for the game's own skin.
fn textures(profile: &Value) -> Option<(String, bool)> {
    let property = profile["properties"].as_array()?.iter().find(|property| property["name"] == "textures")?;
    let text = BASE64_STANDARD.decode(property["value"].as_str()?).ok()?;
    let skin = &serde_json::from_slice::<Value>(&text).ok()?["textures"]["SKIN"];
    Some((skin["url"].as_str()?.to_owned(), skin["metadata"]["model"] == "slim"))
}

/// A player's name, the address of the skin, which is always in `trusted`, and the kind of arms.
fn outfit(profile: &str, trusted: &str) -> Result<Option<(String, String, bool)>> {
    let response = http::send("GET", profile, Request::default())?;
    if matches!(response.status, 204 | 404) {
        return Ok(None);
    }
    if !response.ok() {
        bail!("O servidor de skins respondeu com erro {}.", response.status);
    }
    let profile: Value = response.json()?;
    let Some((address, slim)) = textures(&profile) else { return Ok(None) };
    // Mojang still writes the old http addresses, but answers on https.
    let address = address.replacen("http://textures.minecraft.net/", "https://textures.minecraft.net/", 1);
    if !address.starts_with(trusted) {
        bail!("A skin aponta para um lugar inesperado.");
    }
    Ok(Some((profile["name"].as_str().unwrap_or("Skin").to_owned(), address, slim)))
}

/// Reads a profile and its skin, which only comes from `trusted`.
fn worn(profile: &str, trusted: &str) -> Result<Option<Skin>> {
    let Some((name, address, slim)) = outfit(profile, trusted)? else { return Ok(None) };
    Ok(Some(Skin { slim, ..Skin::read(&name, http::get(&address)?)? }))
}

fn of_original(id: &str) -> Result<Option<Skin>> {
    worn(&format!("{MOJANG_SESSIONS}/session/minecraft/profile/{id}"), MOJANG_TEXTURES)
}

/// Where the profile of a Conta Eternal is, and the only place its skin may come from.
fn eternal_profile(id: &str) -> (String, String) {
    let base = base_url();
    (format!("{base}/authlib-injector/sessionserver/session/minecraft/profile/{id}"), format!("{base}/"))
}

fn of_eternal(id: &str) -> Result<Option<Skin>> {
    let (profile, trusted) = eternal_profile(id);
    worn(&profile, &trusted)
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

/// The accounts of the group with these names.
fn profiles(names: &[String]) -> Result<Vec<Profile>> {
    let mut found = Vec::new();
    for some in names.chunks(10) {
        let response = http::post_json(&format!("{}/authlib-injector/api/profiles/minecraft", base_url()), &json!(some))?;
        if !response.ok() {
            bail!("O servidor de contas respondeu com erro {}.", response.status);
        }
        found.extend(response.json::<Vec<Profile>>()?);
    }
    found.retain(|profile| profile.id.len() == 32 && profile.id.bytes().all(|b| b.is_ascii_hexdigit()) && valid_nickname(&profile.name));
    Ok(found)
}

/// The skin of whoever has this nickname: an account that bought the game or, without one, a
/// Conta Eternal.
pub fn find(name: &str) -> Result<Skin> {
    let name = name.trim();
    if !valid_nickname(name) {
        bail!("Nicks têm de 3 a 16 letras, números ou _.");
    }
    let response = http::send("GET", &format!("https://api.mojang.com/users/profiles/minecraft/{name}"), Request::default())?;
    let mut exists = false;
    if response.status == 200 && !response.body.is_empty() {
        exists = true;
        if let Some(skin) = of_original(&response.json::<Profile>()?.id)? {
            return Ok(skin);
        }
    }
    for profile in profiles(&[name.to_owned()]).unwrap_or_default() {
        exists = true;
        if let Some(skin) = of_eternal(&profile.id)? {
            return Ok(skin);
        }
    }
    if exists { bail!("{name} usa a skin padrão do Minecraft.") } else { bail!("Nenhuma conta com o nick {name} foi encontrada.") }
}

/// What somebody of the group wore when the server was last asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Worn {
    /// In seconds since 1970.
    checked: u64,
    name: String,
    /// The picture beside the list; nothing for the game's own skin or for who has no account.
    file: Option<String>,
    slim: bool,
}

/// By nickname in small letters.
type Group = BTreeMap<String, Worn>;

/// The ranking and the skins screen ask at the same time, and the second uses the first's answer.
static GROUP: Mutex<()> = Mutex::new(());

fn group_folder(paths: &Paths) -> PathBuf {
    paths.cache().join("group")
}

fn read_group(folder: &Path) -> Group {
    std::fs::read(folder.join("worn.json")).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write_group(folder: &Path, group: &Group) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    platform::write_atomic(&folder.join("worn.json"), &serde_json::to_vec_pretty(group)?)
}

/// A changed skin has to be asked for again.
fn forget_worn(paths: &Paths, name: &str) {
    let _one = GROUP.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = group_folder(paths);
    let mut group = read_group(&folder);
    if group.remove(&name.to_lowercase()).is_some()
        && let Err(error) = write_group(&folder, &group)
    {
        log::warn!(target: "conta", "A skin guardada de {name} continua a antiga: {error:#}");
    }
}

/// What the players of the group wear, for the ranking and for exploring. The server is only
/// asked about who was not checked in the last hours.
pub fn of_group(paths: &Paths, names: &[String]) -> Result<Vec<Skin>> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    remembered(&group_folder(paths), names, now, |due| worn_by(&group_folder(paths), due, now))
}

fn remembered(folder: &Path, names: &[String], now: u64, ask: impl FnOnce(&[String]) -> Result<Vec<Worn>>) -> Result<Vec<Skin>> {
    let _one = GROUP.lock().unwrap_or_else(PoisonError::into_inner);
    let mut group = read_group(folder);
    let good = |worn: &Worn| {
        worn.checked <= now && now - worn.checked < FRESH && worn.file.as_ref().is_none_or(|file| folder.join(file).is_file())
    };
    let due: Vec<_> = names.iter().filter(|name| !group.get(&name.to_lowercase()).is_some_and(good)).cloned().collect();
    if !due.is_empty() {
        match ask(&due) {
            Ok(answers) => {
                group.extend(answers.into_iter().map(|worn| (worn.name.to_lowercase(), worn)));
                if let Err(error) = write_group(folder, &group) {
                    log::warn!(target: "conta", "As skins do grupo não foram guardadas: {error:#}");
                }
            }
            // The old ones are better than none.
            Err(error) if names.iter().any(|name| group.contains_key(&name.to_lowercase())) => {
                log::warn!(target: "rede", "Sem skins novas do grupo: {error:#}");
            }
            Err(error) => return Err(error),
        }
    }
    let worn = names.iter().filter_map(|name| group.get(&name.to_lowercase()));
    let mut found: Vec<_> = worn
        .filter_map(|worn| {
            let png = std::fs::read(folder.join(worn.file.as_ref()?)).ok()?;
            Some(Skin { slim: worn.slim, ..Skin::read(&worn.name, png).ok()? })
        })
        .collect();
    found.sort_by_key(|skin| skin.name.to_lowercase());
    Ok(found)
}

/// Asks the server what these players wear, and keeps the pictures that are not here yet.
/// Whoever could not be asked is missing from the answer.
fn worn_by(folder: &Path, names: &[String], now: u64) -> Result<Vec<Worn>> {
    let profiles = profiles(names)?;
    std::fs::create_dir_all(folder)?;
    let nothing = |name: &str| Worn { checked: now, name: name.to_owned(), file: None, slim: false };
    let look = |profile: &Profile| -> Result<Worn> {
        let (address, trusted) = eternal_profile(&profile.id);
        let Some((_, address, slim)) = outfit(&address, &trusted)? else { return Ok(nothing(&profile.name)) };
        // The address changes with the picture.
        let file = format!("{}.png", hash::sha256(address.as_bytes()));
        if !folder.join(&file).is_file() {
            platform::write_atomic(&folder.join(&file), &Skin::read(&profile.name, http::get(&address)?)?.png)?;
        }
        Ok(Worn { file: Some(file), slim, ..nothing(&profile.name) })
    };
    let without = names.iter().filter(|name| !profiles.iter().any(|profile| profile.name.eq_ignore_ascii_case(name)));
    let found = Mutex::new(without.map(|name| nothing(name)).collect::<Vec<_>>());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some(profile) = profiles.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    match look(profile) {
                        Ok(worn) => found.lock().unwrap().push(worn),
                        Err(error) => log::warn!(target: "rede", "Sem a skin de {}: {error:#}", profile.name),
                    }
                }
            });
        }
    });
    Ok(found.into_inner().unwrap())
}

/// A skin of the server's catalog.
#[derive(Clone, Debug)]
pub struct Shared {
    pub skin: Skin,
    /// Who shared it, or nothing for the well-known ones the server chose.
    pub author: Option<String>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    name: String,
    title: String,
    #[serde(default)]
    slim: bool,
}

/// What the group shared and the well-known skins. Pictures stay in the cache by number.
pub fn shared(paths: &Paths) -> Result<Vec<Shared>> {
    #[derive(Deserialize)]
    struct Catalog {
        skins: Vec<Listed>,
        #[serde(default)]
        featured: Vec<Listed>,
    }
    let catalog: Catalog = http::get_json(&format!("{SITE}/api/gallery/skins?limit=120"))?;
    let cache = paths.cache().join("skins");
    std::fs::create_dir_all(&cache)?;
    let entries = catalog.skins.into_iter().map(|entry| (entry, true)).chain(catalog.featured.into_iter().map(|entry| (entry, false)));
    let entries: Vec<_> = entries
        .filter(|(entry, _)| entry.id.len() == 16 && entry.id.bytes().all(|b| b.is_ascii_hexdigit()) && valid_nickname(&entry.name))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((entry, by_player)) = entries.get(index) else { break };
                    let file = cache.join(format!("{}.png", entry.id));
                    let title: String = entry.title.chars().filter(|c| !c.is_control()).take(32).collect();
                    let read = |png: Vec<u8>| Skin::read(&title, png);
                    let saved = std::fs::read(&file).ok().and_then(|png| read(png).ok());
                    let skin = saved.or_else(|| {
                        let skin = read(http::get(&format!("{SITE}/api/gallery/skins/{}.png", entry.id)).ok()?).ok()?;
                        let _ = platform::write_atomic(&file, &skin.png);
                        Some(skin)
                    });
                    if let Some(skin) = skin {
                        let shared = Shared { skin: Skin { slim: entry.slim, ..skin }, author: by_player.then(|| entry.name.clone()) };
                        found.lock().unwrap().push((index, shared));
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|(index, _)| *index);
    Ok(found.into_iter().map(|(_, shared)| shared).collect())
}

/// The game's own skin, from a version that is already installed.
pub fn standard(paths: &Paths) -> Option<Skin> {
    let versions = std::fs::read_dir(paths.versions()).ok()?.flatten();
    for version in versions {
        let jar = paths.version_jar(&version.file_name().to_string_lossy());
        for name in ["assets/minecraft/textures/entity/player/wide/steve.png", "assets/minecraft/textures/entity/steve.png"] {
            if let Some(skin) = crate::download::read_entry(&jar, name).ok().flatten().and_then(|png| Skin::read("Steve", png).ok()) {
                return Some(skin);
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::state::scratch;

    /// A skin painted with one color, with `holes` left transparent.
    pub(crate) fn painted(height: u32, color: [u8; 3], holes: fn(u32, u32) -> bool) -> Vec<u8> {
        let image =
            image::RgbaImage::from_fn(64, height, |x, y| image::Rgba([color[0], color[1], color[2], if holes(x, y) { 0 } else { 255 }]));
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    }

    #[test]
    fn the_skins_of_the_group_are_asked_for_once() {
        let paths = scratch("group-skins");
        let folder = group_folder(&paths);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), painted(64, [9; 3], |_, _| false)).unwrap();
        let names = ["Alex".to_owned(), "SemConta".to_owned()];
        let worn = |name: &str, file: Option<&str>, checked| Worn { checked, name: name.into(), file: file.map(str::to_owned), slim: true };
        let first = |due: &[String]| {
            assert_eq!(due, names);
            Ok(vec![worn("Alex", Some("a.png"), 1000), worn("SemConta", None, 1000)])
        };
        let none = |_: &[String]| -> Result<Vec<Worn>> { panic!("o servidor não devia ser chamado") };
        let found = |list: Vec<Skin>| list.into_iter().map(|skin| (skin.name, skin.slim)).collect::<Vec<_>>();
        let alex = vec![("Alex".to_owned(), true)];
        assert_eq!(found(remembered(&folder, &names, 1000, first).unwrap()), alex);
        assert_eq!(found(remembered(&folder, &names, 1000 + FRESH - 1, none).unwrap()), alex);
        // Too old, with the server away: the ones kept here still serve.
        assert_eq!(found(remembered(&folder, &names, 1000 + FRESH, |_| bail!("sem rede")).unwrap()), alex);
        // After changing the skin, only that one is asked for.
        forget_worn(&paths, "ALEX");
        let again = |due: &[String]| {
            assert_eq!(due, ["Alex"]);
            Ok(vec![worn("Alex", None, 1001)])
        };
        assert!(remembered(&folder, &names, 1001, again).unwrap().is_empty());
        assert!(remembered(&folder, &["Outro".to_owned()], 1001, |_| bail!("sem rede")).is_err());
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn only_skins_are_accepted() {
        assert!(Skin::read("a", b"nada".to_vec()).unwrap_err().to_string().contains("PNG"));
        assert!(Skin::read("a", painted(48, [0; 3], |_, _| false)).unwrap_err().to_string().contains("64 × 48"));
        assert!(!Skin::read("a", painted(64, [9; 3], |_, _| false)).unwrap().slim);
        assert!(Skin::read("a", painted(64, [9; 3], |x, y| (54..56).contains(&x) && y >= 20)).unwrap().slim);
    }

    #[test]
    fn old_skins_get_the_other_arm_and_lose_a_solid_hat() {
        let skin = Skin::read("a", painted(32, [200, 10, 10], |_, _| false)).unwrap();
        let alpha = |x: usize, y: usize| skin.pixels[(y * SIDE + x) * 4 + 3];
        assert_eq!((alpha(8, 8), alpha(40, 8)), (255, 0), "cabeça e chapéu");
        assert_eq!((alpha(20, 52), alpha(36, 52), alpha(4, 36)), (255, 255, 0), "perna, braço e calça de fora");
        let hat = Skin::read("a", painted(32, [200, 10, 10], |x, y| x == 32 && y == 0)).unwrap();
        assert_eq!(hat.pixels[(8 * SIDE + 40) * 4 + 3], 255);
    }

    #[test]
    fn the_gallery_keeps_each_skin_once() {
        let paths = scratch("skins");
        let red = Skin::read("Vermelha: 1/2", painted(64, [200, 0, 0], |_, _| false)).unwrap();
        let blue = Skin::read("Azul", painted(64, [0, 0, 200], |_, _| false)).unwrap();
        let kept = keep(&paths, &red).unwrap();
        assert_eq!(kept.name, "Vermelha  1 2");
        assert_eq!(keep(&paths, &Skin { name: "Outra".into(), ..red.clone() }).unwrap().name, kept.name);
        keep(&paths, &blue).unwrap();
        std::fs::write(paths.skins().join("texto.png"), "x").unwrap();
        assert_eq!(gallery(&paths).iter().map(|skin| skin.name.as_str()).collect::<Vec<_>>(), ["Azul", "Vermelha  1 2"]);

        // The arms the player chose are remembered.
        set_arms(&paths, &kept, true).unwrap();
        assert!(gallery(&paths)[1].slim);

        let steve = Account::Nickname("Steve".into());
        assert!(current(&paths, &steve).unwrap().is_none());
        assert!(wear(&paths, &steve, &blue).unwrap().same(&blue));
        assert!(current(&paths, &steve).unwrap().unwrap().same(&blue));
        // Each nickname has its own.
        let alex = Account::Nickname("Alex".into());
        assert!(current(&paths, &alex).unwrap().is_none());
        wear(&paths, &alex, &red).unwrap();
        assert!(current(&paths, &steve).unwrap().unwrap().same(&blue));
        take_off(&paths, &steve).unwrap();
        assert!(current(&paths, &steve).unwrap().is_none());
        assert!(current(&paths, &alex).unwrap().unwrap().same(&red));
        undress(&paths, &kept).unwrap();
        assert!(nicknames(&paths).is_empty());
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn profiles_say_where_the_skin_is() {
        let inside = |text: &str| json!({"name": "Steve", "properties": [{"name": "textures", "value": BASE64_STANDARD.encode(text)}]});
        let slim = inside(r#"{"textures": {"SKIN": {"url": "http://x/y", "metadata": {"model": "slim"}}}}"#);
        assert_eq!(textures(&slim), Some(("http://x/y".to_owned(), true)));
        assert_eq!(textures(&inside(r#"{"textures": {}}"#)), None);
        assert_eq!(textures(&json!({"id": "x"})), None);
    }

    #[test]
    fn the_form_is_the_one_servers_read() {
        let skin = Skin::read("a", painted(64, [1; 3], |_, _| false)).unwrap();
        let body = form("limite", &skin);
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--limite\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\nclassic\r\n--limite\r\n"), "{text}");
        assert!(
            text.contains("name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n")
                && body.ends_with(b"\r\n--limite--\r\n")
        );
        assert!(body.windows(skin.png.len()).any(|part| part == &*skin.png));
    }
}
