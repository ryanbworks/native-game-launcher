//! Draws every screen with sample data into PNG files, without touching the player's
//! folder or the network. Used to review the design and to test on machines with no display.

use crate::app::{App, Detail, Dialog, Load, Recent, Screen};
use crate::play::Play;
use eframe::egui::{ColorImage, Context, Ui, ViewportCommand};
use eternal_core::account::{Account, EternalSession, MicrosoftSession, offline_uuid};
use eternal_core::boost::{Boost, BoostKind};
use eternal_core::horizon::Status;
use eternal_core::instance::{Instance, World, now};
use eternal_core::journal::Detail as Detailing;
use eternal_core::log;
use eternal_core::log_reader;
use eternal_core::microsoft::DeviceCode;
use eternal_core::modrinth::Project;
use eternal_core::paths::Paths;
use eternal_core::platform;
use eternal_core::realms::{Manifest, ManifestFile, News, Player, Seen};
use eternal_core::skins::{self, Skin};
use eternal_core::task::Task;
use eternal_core::versions::{Kind, Loader, LoaderKind, OptiFine, Version};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

type Setup = fn(&mut App);
/// A picture of the window and the frame it was asked in.
type Shot = (u32, Arc<ColorImage>);

pub struct Preview {
    app: App,
    folder: PathBuf,
    scratch: PathBuf,
    step: usize,
    /// Frames since the screen changed: animations and fonts need a few to settle.
    frames: u32,
    /// Keeps the first frames of every change instead of the settled screen.
    film: bool,
    /// Seconds of work in each frame.
    costs: Vec<f32>,
    shots: (Sender<Shot>, Receiver<Shot>),
}

const SCREENS: &[(&str, Setup)] = &[
    ("1-inicio", |app| app.screen = Screen::Home),
    ("2-inicio-baixando", |app| {
        let task = Arc::new(Task::default());
        task.stage("Baixando o Minecraft 1.21.11");
        task.advance(46, 100);
        app.play = Some(Play { instance: "sobrevivencia".into(), task, open: false, leave: false });
    }),
    ("3-versoes", |app| {
        app.play = None;
        app.screen = Screen::Versions;
    }),
    ("3b-versoes-optifine", |app| {
        app.choose("1.20.1");
        (app.browse.loader, app.browse.boost, app.browse.cover) = (Some(LoaderKind::Forge), Some(BoostKind::OptiFine), 1);
    }),
    ("3c-versoes-instalacoes", |app| {
        let loader = Some(Loader { kind: LoaderKind::NeoForge, version: Some("21.11.38".into()) });
        if let Ok(instance) = Instance::create(&app.paths, "Teste de shaders", "1.21.11", loader, None, "ilhas") {
            app.instances.push(instance);
        }
        app.choose("1.21.11");
        eframe::egui::Popup::open_id(&app.ctx, crate::screens::versions::popup("1.21.11"));
    }),
    ("3d-versoes-remover", |app| {
        eframe::egui::Popup::close_all(&app.ctx);
        app.instances.pop();
        app.detail.confirm = app.instances.iter().find(|instance| instance.version == "1.21.11").map(|instance| instance.id.clone());
    }),
    ("3e-versoes-horizon", |app| {
        app.detail.confirm = None;
        app.choose(crate::screens::versions::HORIZON);
    }),
    ("3f-horizon", |app| {
        if let Ok(instance) = Instance::create_horizon(&app.paths, "Minecraft em Rust", "horizonte") {
            app.open_instance(&instance.id);
            app.instances.push(instance);
        }
        app.detail.horizon = Some(Status { version: Some("nightly-2026-12-29-1f3c9ab".into()), account: Some("LunaCraft".into()) });
    }),
    ("3g-horizon-codigo", |app| {
        app.detail.horizon = None;
        app.code = Some(DeviceCode { address: "https://www.microsoft.com/link".into(), code: "K7WQ4XPZ".into() });
    }),
    ("4-mods", |app| {
        app.code = None;
        app.instances.pop();
        let id = app.instances.iter().find(|instance| instance.name == "Sobrevivência").map(|instance| instance.id.clone());
        app.open_instance(&id.unwrap_or_default());
    }),
    ("5-modrinth", |app| {
        let project = |title: &str, description: &str| Project {
            project_id: title.into(),
            title: title.into(),
            description: description.into(),
            downloads: 1,
        };
        app.detail = Detail {
            searching: true,
            found: Some(Load::Ready(vec![
                project("Sodium", "The fastest and most compatible rendering optimization mod for Minecraft."),
                project("Iris Shaders", "A modern shader pack loader for Minecraft."),
                project("Mod Menu", "Adds a mod menu to view the list of mods you have installed."),
            ])),
            installed: vec!["Sodium".into()],
            ..Detail::default()
        };
    }),
    ("5b-ajustes", |app| app.detail = Detail { about: true, ..Detail::default() }),
    ("5c-skins", |app| app.screen = Screen::Skins),
    ("6-realms", |app| app.screen = Screen::Realms(0)),
    ("7-realms-mods", |app| app.screen = Screen::Realms(1)),
    ("7b-realms-capturas", |app| app.screen = Screen::Realms(2)),
    ("7c-realms-captura", crate::screens::captures::open_first),
    ("7d-realms-skins", |app| app.screen = Screen::Realms(3)),
    ("8-realms-ranking", |app| app.screen = Screen::Realms(4)),
    ("9-realms-novidades", |app| app.screen = Screen::Realms(5)),
    ("10-configuracoes", |app| app.screen = Screen::Settings(0)),
    ("10b-configuracoes-jogo", |app| app.screen = Screen::Settings(1)),
    ("10c-configuracoes-avancado", |app| app.screen = Screen::Settings(2)),
    ("10d-configuracoes-espaco", |app| app.screen = Screen::Settings(3)),
    ("10e-registros", |app| app.screen = Screen::Settings(4)),
    ("10f-registros-erro", |app| {
        crate::screens::logs::open_last_error(app);
        app.say_with_log("O Minecraft fechou com erro (1). Faltou memória para o jogo.", "sobrevivencia".into());
    }),
    ("10g-registros-jogos", |app| {
        app.notice = None;
        app.open_log(Some("sobrevivencia"));
    }),
    ("10h-registros-lista", |app| eframe::egui::Popup::open_id(&app.ctx, crate::screens::logs::popup())),
    ("11-contas", |app| {
        eframe::egui::Popup::close_all(&app.ctx);
        app.screen = Screen::Home;
        eframe::egui::Popup::open_id(&app.ctx, crate::screens::switcher::id());
    }),
    ("11b-contas-remover", |app| app.leaving = app.accounts.get(1).map(Account::key)),
    ("11c-conta-nova", |app| {
        eframe::egui::Popup::close_all(&app.ctx);
        app.dialog = Some(Dialog::account(None, false, None));
    }),
    ("12-conta-eternal", |app| {
        let pending = crate::play::Pending { instance: Instance::realms(), destination: None };
        app.screen = Screen::Realms(0);
        app.dialog = Some(Dialog::account(app.account.as_ref(), true, Some(pending)));
    }),
    ("12b-conta-eternal-entrar", |app| {
        if let Some(dialog) = &mut app.dialog {
            dialog.another = true;
        }
    }),
    ("13-vazio", |app| {
        app.dialog = None;
        app.account = None;
        app.accounts.clear();
        app.instances.clear();
        app.recents.clear();
        app.screen = Screen::Home;
        app.say("Não deu para baixar o Java 21: Sem resposta do servidor. Confira sua internet.", true);
    }),
];

impl Preview {
    pub fn new(ctx: &Context, folder: PathBuf, film: bool) -> Self {
        let scratch = std::env::temp_dir().join(format!("eternal-preview-{}", std::process::id()));
        let mut app = App::offline(ctx, Paths { data: scratch.clone() });
        sample(&mut app);
        sample_files(&mut app);
        SCREENS[0].1(&mut app);
        Self { app, folder, scratch, step: 0, frames: 0, film, costs: Vec::new(), shots: channel() }
    }
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.app.show(ui);
        self.frames += 1;
        ui.ctx().request_repaint();
        self.costs.extend(frame.info().cpu_usage);
        const SETTLED: u32 = 80;
        const END: u32 = 110;
        // In a film, the last screen settles first, so every change starts from a still picture.
        let wanted = if self.film { (1..=FILM).contains(&self.frames) } else { self.frames == SETTLED };
        if wanted {
            let (shots, number) = (self.shots.0.clone(), self.frames);
            ui.ctx().request_screenshot(move |image| {
                let _ = shots.send((number, image));
            });
        }
        // Writing the files takes longer than a frame, so it waits until nothing moves.
        if self.frames < END {
            return;
        }
        let _ = std::fs::create_dir_all(&self.folder);
        for (number, shot) in self.shots.1.try_iter() {
            let mut name = SCREENS[self.step].0.to_owned();
            if self.film {
                name += &format!("-{number:02}");
            }
            let file = self.folder.join(name + ".png");
            let bytes: Vec<u8> = shot.pixels().iter().flat_map(|pixel| pixel.to_array()).collect();
            let [width, height] = shot.resolution().map(|side| side as u32);
            if let Err(error) = image::save_buffer(&file, &bytes, width, height, image::ExtendedColorType::Rgba8) {
                eprintln!("{}: {error}", file.display());
            }
        }
        self.measure();
        self.step += 1;
        self.frames = 0;
        match SCREENS.get(self.step) {
            Some((_, setup)) => setup(&mut self.app),
            None => {
                let _ = std::fs::remove_dir_all(&self.scratch);
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

/// How many frames of a change a film keeps.
const FILM: u32 = 14;

impl Preview {
    /// Writes how long the frames of this screen took, for finding what makes movement stutter.
    fn measure(&mut self) {
        self.costs.sort_by(f32::total_cmp);
        let at = |part: f32| self.costs.get(((self.costs.len() - 1) as f32 * part) as usize).copied().unwrap_or_default() * 1000.0;
        let line = format!("{:<24} metade em {:.2} ms, 95% em {:.2} ms, pior {:.2} ms\n", SCREENS[self.step].0, at(0.5), at(0.95), at(1.0));
        let file = std::fs::OpenOptions::new().create(true).append(true).open(self.folder.join("tempos.txt"));
        let _ = file.and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
        self.costs.clear();
    }
}

/// A skin drawn here, so that the preview needs nobody's.
pub fn sample_skin(hair: u32, skin: u32, shirt: u32, trousers: u32, slim: bool) -> Vec<u8> {
    let mut image = image::RgbaImage::new(64, 64);
    let mut paint = |x: u32, y: u32, w: u32, h: u32, color: u32| {
        for (x, y) in (x..x + w).flat_map(|x| (y..y + h).map(move |y| (x, y))) {
            // A little noise, as every skin has.
            let light = 100 - (x * 7 + y * 13) % 9;
            let part = |shift: u32| ((color >> shift & 0xFF) * light / 100) as u8;
            image.put_pixel(x, y, image::Rgba([part(16), part(8), part(0), 255]));
        }
    };
    paint(0, 0, 32, 16, hair);
    paint(8, 10, 8, 6, skin);
    paint(16, 0, 8, 8, skin);
    for x in [9, 13] {
        paint(x, 12, 2, 1, 0xFFFFFF);
        paint(x + u32::from(x == 9), 12, 1, 1, 0x3A4A8A);
    }
    paint(11, 14, 2, 1, 0x7A4A3A);
    paint(16, 16, 24, 16, shirt);
    for (x, y) in [(0, 16), (16, 48)] {
        paint(x, y, 16, 16, trousers);
        paint(x, y + 13, 16, 3, 0x3A3A40);
    }
    let arm = if slim { 14 } else { 16 };
    for (x, y) in [(40, 16), (32, 48)] {
        paint(x, y, arm, 16, skin);
        paint(x, y, arm, 8, shirt);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    let _ = image.write_to(&mut png, image::ImageFormat::Png);
    png.into_inner()
}

/// What the captures, the skins and the logs read from disk.
fn sample_files(app: &mut App) {
    let skins = [
        ("Aurora", 0xB5482F, 0xE3B48F, 0x2F6B4F, 0x3B2F5A, true),
        ("Capitão", 0x20222B, 0xA9744F, 0x8A2F2F, 0x2A2A33, false),
        ("Fazendeira", 0xD9A520, 0xE3B48F, 0x4A78B0, 0x3A5C8A, true),
        ("Minerador", 0x3B2417, 0xC68E6A, 0x2E8F9A, 0x3A3A88, false),
        ("Monge", 0x7C5238, 0x7C5238, 0xC87A20, 0xA85A18, false),
        ("Noite", 0x15151C, 0xC68E6A, 0x23232E, 0x17171F, true),
        ("Vovô", 0xDDDDDD, 0xE3B48F, 0x5B3A22, 0x4A4A4A, false),
    ];
    for (name, hair, skin, shirt, trousers, slim) in skins {
        let kept = Skin::read(name, sample_skin(hair, skin, shirt, trousers, slim)).and_then(|skin| skins::keep(&app.paths, &skin));
        if let ("Minerador", Ok(skin), Some(account)) = (name, &kept, &app.account) {
            let _ = skins::wear(&app.paths, account, skin);
        }
    }
    // Written without the network: nobody asks a server for these.
    for (name, skin) in [("Steve", "Minerador"), ("Noite_BR", "Noite"), ("Aurora_", "Aurora")] {
        if let Some(skin) = skins::gallery(&app.paths).into_iter().find(|own| own.name == skin) {
            let _ = skins::wear(&app.paths, &Account::Nickname(name.into()), &skin);
        }
    }
    let eternal =
        EternalSession { name: "Aurora_".into(), uuid: offline_uuid("Aurora_"), access_token: String::new(), client_token: String::new() };
    let original = MicrosoftSession {
        name: "LunaCraft".into(),
        uuid: offline_uuid("LunaCraft"),
        access_token: String::new(),
        client_id: String::new(),
        refresh_token: String::new(),
        expires: 0,
    };
    app.accounts = vec![
        Account::Nickname("Steve".into()),
        Account::Nickname("Noite_BR".into()),
        Account::Eternal(eternal),
        Account::Microsoft(original),
    ];
    for (index, worn) in [(1, "Noite_BR"), (2, "Aurora_")] {
        app.dress(app.accounts[index].key(), skins::of_nickname(&app.paths, worn));
    }
    app.refresh_skin();

    let game = app.paths.realms_game();
    let folder = game.join("screenshots");
    let _ = std::fs::create_dir_all(&folder);
    for (index, (.., picture)) in crate::art::SCENES.iter().enumerate() {
        let _ = std::fs::write(folder.join(format!("2026-12-2{index}_21.0{index}.14.jpg")), picture);
    }
    let _ = std::fs::create_dir_all(game.join("mods"));
    for file in ["xaeros-minimap-24.2.jar", "appleskin-2.5.1.jar", "zoomify-2.1.jar.disabled"] {
        let _ = std::fs::write(game.join("mods").join(file), "");
    }

    if eternal_core::journal::start(&app.paths, Detailing::Everything, 5).is_ok() {
        log::info!(target: "launcher", "{}", eternal_core::journal::introduce(&app.paths));
        log_reader::announce(&app.instances[3]);
        log::info!(target: "jogo", "O jogo abriu, processo 9120");
        log::info!(target: "jogo", "O jogo fechou normalmente depois de 48 min");
        log_reader::announce(&app.instances[1]);
        for (name, time) in [("version_manifest_v2.json", 182), ("1.21.11.json", 96), ("fabric-loader-0.20.1.jar", 143)] {
            log::debug!(target: "rede", "GET https://piston-meta.mojang.com/mc/{name}: 200 em {time} ms");
        }
        log::warn!(target: "rede", "cdn.modrinth.com demorou a responder. Tentando de novo em 1 s");
        log::info!(target: "mods", "5 de 6 mods ligados");
        log::info!(target: "jogo", "Minecraft aberto, processo 14212");
        let crash = "O jogo fechou com o código 1\njava.lang.OutOfMemoryError: Java heap space\n    at net.minecraft.class_310.method_1523";
        log::error!(target: "jogo", "{crash}");
    }
    // Hours ago, installation and how it ended.
    let ends = [
        (1, 1, "[INFO] [launcher] Fechou normalmente depois de 1 h 12 min"),
        (3, 1, "[ERRO] [launcher] Fechou com erro depois de 2 min, código 1. Faltou memória para o jogo."),
        (26, 3, "[INFO] [launcher] Fechou normalmente depois de 48 min"),
        (30, 2, "[INFO] [launcher] Fechou normalmente depois de 2 h 5 min"),
        (75, 1, "[INFO] [launcher] Fechou normalmente depois de 35 min"),
    ];
    for (hours, index, end) in ends {
        let instance = &app.instances[index];
        let when = platform::local_time(SystemTime::now() - Duration::from_secs(hours * 3600));
        let head = format!("{when} [INFO] [launcher] {}\n    Minecraft {}", instance.name, instance.version);
        let game = "[main/INFO]: Loading Minecraft with Fabric Loader\n[21:04:12] [Render thread/INFO]: Setting user: Steve\n[21:04:15] [Render thread/WARN]: Missing sound for event: minecraft:item.goat_horn.play\n[21:04:16] [Render thread/INFO]: OpenAL initialized on device\n[21:04:18] [Render thread/INFO]: Created: 1024x1024 atlas";
        let text = format!("{head}\n    {}\n    Steve\n[21:04:10] {game}\n{when} {end}\n", instance.description());
        let folder = instance.game_dir(&app.paths).join("logs");
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(folder.join(format!("launcher-console-{}.log", when.file_name())), text);
    }
}

fn sample(app: &mut App) {
    let day = 86_400;
    let loader = |kind, version: &str| Some(Loader { kind, version: Some(version.to_owned()) });
    let games = [
        ("Última versão", "26.4.1", None, "campina", 4),
        ("Sobrevivência", "1.21.11", loader(LoaderKind::Fabric, "0.20.1"), "cerejeiras", 1),
        ("Fábrica", "1.21.1", loader(LoaderKind::NeoForge, "21.1.269"), "nether", 40),
        ("PvP clássico", "1.8.9", None, "ilhas", 41),
        ("Nostalgia", "b1.7.3", None, "praia", 90),
    ];
    for (name, version, loader, cover, days) in games {
        let boost = match version {
            "1.21.11" => Some(Boost::mods("Sodium")),
            "1.8.9" => Some(Boost::optifine("OptiFine_1.8.9_HD_U_M5.jar")),
            _ => None,
        };
        if let Ok(mut instance) = Instance::create(&app.paths, name, version, loader, boost, cover) {
            instance.last_played = Some(now() - days * day);
            let _ = instance.save(&app.paths);
            app.instances.push(instance);
        }
    }
    let mods = app.instances[1].game_dir(&app.paths).join("mods");
    let _ = std::fs::create_dir_all(&mods);
    for file in [
        "sodium-fabric-0.8.2.jar",
        "lithium-fabric-0.21.0.jar",
        "iris-1.10.4.jar",
        "fabric-api-0.140.0.jar",
        "modmenu-17.0.0.jar.disabled",
        "xaeros-minimap-25.3.1.jar",
    ] {
        let _ = std::fs::write(mods.join(file), "");
    }
    app.selected = 1;
    let world = |index: usize, folder: &str, days: u64| Recent {
        instance: app.instances[index].clone(),
        world: World { folder: folder.into(), played: now() - days * day },
    };
    app.recents = vec![world(1, "Vila do Lago", 1), world(3, "Arena de treino", 41), world(2, "Base do Nether", 44)];
    app.account = Some(Account::Nickname("Steve".into()));

    let all = [Some(LoaderKind::Fabric), Some(LoaderKind::Forge), Some(LoaderKind::NeoForge), Some(LoaderKind::Quilt)];
    let version = |id: &str, kind: Kind, date: &str| Version {
        id: id.into(),
        kind,
        date: date.into(),
        url: String::new(),
        sha1: String::new(),
        loaders: all
            .iter()
            .flatten()
            .map(|kind| Loader { kind: *kind, version: (*kind == LoaderKind::Forge).then(|| "68.0.2".to_owned()) })
            .collect(),
        optifine: (!id.starts_with("26.4") && kind == Kind::Release).then(|| OptiFine {
            build: format!("OptiFine_{id}_HD_U_I6.jar"),
            partner: Some(Loader { kind: LoaderKind::Forge, version: Some("47.2.18".to_owned()) }),
        }),
        fast_mods: if kind == Kind::Release { vec![(LoaderKind::Fabric, "Sodium"), (LoaderKind::Quilt, "Sodium")] } else { Vec::new() },
    };
    app.versions = Load::Ready(vec![
        version("26.4.1", Kind::Release, "2026-12-17"),
        version("26.4", Kind::Release, "2026-12-08"),
        version("26.4-rc-2", Kind::Snapshot, "2026-12-07"),
        version("26.3", Kind::Release, "2026-09-15"),
        version("26.2", Kind::Release, "2026-06-16"),
        version("26.1.2", Kind::Release, "2026-04-09"),
        version("26.1.1", Kind::Release, "2026-04-01"),
        version("26.1", Kind::Release, "2026-03-24"),
        version("1.21.11", Kind::Release, "2025-12-09"),
        version("1.21.10", Kind::Release, "2025-10-07"),
        version("1.21.9", Kind::Release, "2025-09-30"),
        version("1.20.1", Kind::Release, "2023-06-12"),
        version("1.12.2", Kind::Release, "2017-09-18"),
        version("1.8.9", Kind::Release, "2015-12-09"),
        version("1.7.10", Kind::Release, "2014-06-26"),
        version("b1.7.3", Kind::OldBeta, "2011-07-08"),
        version("a1.2.6", Kind::OldAlpha, "2010-12-03"),
    ]);
    app.choose("26.4.1");

    let news = |title: &str, body: &str| News {
        title: title.into(),
        body: body.into(),
        date: "14 nov 2026".into(),
        url: Some("https://exemplo.dev".into()),
    };
    app.news = Load::Ready(vec![
        news("Endereço novo: mc-eternal.ryanbarreto.dev", "O launcher já coloca o Eternal Realms no topo da sua lista de servidores."),
        news("Conquistas e perfis de desempenho", "Sequências de dias, presença no mês, coruja, fotógrafo e mais."),
        news("Galeria do grupo", "Compartilhe as fotos que você tira com F2."),
    ]);
    let players = [
        ("Aurora_", 312, true),
        ("Pedrinho", 167, true),
        ("Steve", 96, false),
        ("LunaCraft", 71, false),
        ("Tijolo", 54, false),
        ("Rafa_99", 12, false),
    ];
    app.seen = [("Steve", 9 * 3600), ("LunaCraft", day), ("Tijolo", 3 * day), ("Rafa_99", 40 * day)]
        .map(|(name, ago)| (name.to_lowercase(), Some(Seen { last_played: now() - ago, total_seconds: 0 })))
        .into();
    app.ranking = Load::Ready(
        players
            .iter()
            .enumerate()
            .map(|(index, (name, hours, online))| Player {
                rank: index as u32 + 1,
                name: (*name).into(),
                total_seconds: hours * 3600 + index as u64 * 600,
                last_played: None,
                online: *online,
            })
            .collect(),
    );
    let file =
        |name: &str, size: u64| ManifestFile { path: format!("mods/{name}.jar"), sha256: String::new(), size: Some(size), url: None };
    app.manifest = Load::Ready(Manifest {
        files: vec![
            file("ad_astra-forge-1.20.1-1.15.21", 7_508_773),
            file("create-1.20.1-6.0.8", 18_100_000),
            file("aether-1.20.1-1.5.2", 34_100_000),
            file("modflared-1.20.1", 900_000),
        ],
    });
}
