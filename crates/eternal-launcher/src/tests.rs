//! Drives the real interface without a window: clicks and types like a player would.

use crate::app::{App, Dialog, Load, Screen};
use crate::play::{Pending, Play};
use eframe::egui::{Key, Role, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use eternal_core::account::{Account, EternalSession, offline_uuid};
use eternal_core::accounts;
use eternal_core::boost::{Boost, BoostKind};
use eternal_core::history;
use eternal_core::instance::{Instance, now};
use eternal_core::microsoft::DeviceCode;
use eternal_core::paths::Paths;
use eternal_core::realms::{Manifest, ManifestFile, Player, Seen};
use eternal_core::skins::{self, Skin};
use eternal_core::state::{AfterLaunch, Settings};
use eternal_core::task::Task;
use eternal_core::versions::{Kind, Loader, LoaderKind, OptiFine, Version};
use std::io::Write;

type Window<'a> = Harness<'a, Option<App>>;

/// A launcher over an empty folder, with two versions in the list and no network.
fn open(name: &str, size: (f32, f32)) -> Window<'static> {
    let data = std::env::temp_dir().join(format!("eternal-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut window = Harness::builder().with_size(vec2(size.0, size.1)).with_max_steps(200).build_ui_state(
        // Fonts are ready from the second frame on, so the first one only creates the app.
        move |ui, state: &mut Option<App>| match state {
            Some(app) => app.show(ui),
            None => *state = Some(App::offline(ui.ctx(), Paths { data: data.clone() })),
        },
        None,
    );
    let version = |id: &str, loaders: &[LoaderKind]| Version {
        id: id.into(),
        kind: Kind::Release,
        date: "2025-12-09".into(),
        url: String::new(),
        sha1: String::new(),
        loaders: loaders.iter().map(|kind| Loader { kind: *kind, version: None }).collect(),
        optifine: Some(OptiFine {
            build: format!("OptiFine_{id}_HD_U_M5.jar"),
            partner: Some(Loader { kind: LoaderKind::Forge, version: Some("11.15.1.2318".into()) }),
        }),
        fast_mods: loaders.iter().filter(|kind| **kind == LoaderKind::Fabric).map(|kind| (*kind, "Sodium")).collect(),
    };
    let app = app(&mut window);
    app.versions = Load::Ready(vec![version("1.21.11", &[LoaderKind::Fabric]), version("1.8.9", &[LoaderKind::Forge])]);
    app.choose("1.21.11");
    window.run();
    window
}

fn app<'w>(window: &'w mut Window) -> &'w mut App {
    window.state_mut().as_mut().unwrap()
}

fn click(window: &mut Window, role: Role, label: &str) {
    window.get_by_role_and_label(role, label).click();
    window.run();
}

/// For what runs in the background.
fn wait(window: &mut Window, done: impl Fn(&App) -> bool) {
    let started = std::time::Instant::now();
    while !done(app(window)) {
        assert!(started.elapsed().as_secs() < 20, "demorou demais");
        std::thread::sleep(std::time::Duration::from_millis(20));
        window.step();
    }
    window.run_steps(4);
}

fn close(mut window: Window) {
    let data = app(&mut window).paths.data.clone();
    drop(window);
    // Tests that save nothing never create it.
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn picks_a_nickname_and_keeps_it() {
    let mut window = open("nick", (1280.0, 800.0));
    click(&mut window, Role::Button, "Trocar de conta. Entrar, Sem conta");
    window.get_by_role_and_label(Role::TextInput, "Seu nick").click();
    window.run();
    window.get_by_role_and_label(Role::TextInput, "Seu nick").type_text("Ryan_BR");
    window.run();
    click(&mut window, Role::Button, "Usar este nick");
    let app = app(&mut window);
    assert!(app.dialog.is_none());
    assert!(matches!(&app.account, Some(Account::Nickname(name)) if name == "Ryan_BR"));
    assert!(matches!(accounts::load(&app.paths).1, Some(Account::Nickname(name)) if name == "Ryan_BR"));
    close(window);
}

fn eternal(name: &str, token: &str) -> Account {
    Account::Eternal(EternalSession {
        name: name.into(),
        uuid: offline_uuid(name),
        access_token: token.into(),
        client_token: "cliente".into(),
    })
}

fn add(window: &mut Window, accounts: &[Account]) {
    for account in accounts {
        app(window).use_account(account.clone());
    }
    window.run_steps(4);
}

#[test]
fn several_accounts_take_turns() {
    let mut window = open("contas", (1040.0, 640.0));
    let nick = |name: &str| Account::Nickname(name.into());
    add(&mut window, &[nick("Steve"), nick("Alex"), eternal("Steve", "segredo-velho-1")]);
    let press = |window: &mut Window, role: Role, label: &str| {
        window.get_by_role_and_label(role, label).click();
        window.run_steps(6);
    };
    press(&mut window, Role::Button, "Trocar de conta. Steve, Conta Eternal");
    press(&mut window, Role::RadioButton, "Alex, Nickname");
    assert_eq!(app(&mut window).account, Some(nick("Alex")));
    assert!(window.query_by_role_and_label(Role::Button, "Adicionar conta").is_none(), "o menu fecha ao escolher");

    // Changing to an account keeps the session that another part renewed.
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    accounts::renew(&paths, &eternal("Steve", "segredo-novo-1")).unwrap();
    press(&mut window, Role::Button, "Trocar de conta. Alex, Nickname");
    press(&mut window, Role::RadioButton, "Steve, Conta Eternal");
    assert_eq!(app(&mut window).account, Some(eternal("Steve", "segredo-novo-1")));
    assert_eq!(accounts::load(&paths).1, Some(eternal("Steve", "segredo-novo-1")));

    // One more nickname, from the same menu.
    press(&mut window, Role::Button, "Trocar de conta. Steve, Conta Eternal");
    press(&mut window, Role::Button, "Adicionar conta");
    press(&mut window, Role::TextInput, "Seu nick");
    window.get_by_role_and_label(Role::TextInput, "Seu nick").type_text("Terceiro");
    window.run_steps(4);
    press(&mut window, Role::Button, "Usar este nick");
    assert_eq!((app(&mut window).accounts.len(), app(&mut window).account.clone()), (4, Some(nick("Terceiro"))));

    // Removing asks first, and somebody else takes the place of the one in use.
    press(&mut window, Role::Button, "Trocar de conta. Terceiro, Nickname");
    press(&mut window, Role::Button, "Remover Terceiro, Nickname");
    assert_eq!(app(&mut window).accounts.len(), 4);
    press(&mut window, Role::Button, "Remover?");
    assert_eq!(app(&mut window).accounts.len(), 3);
    assert_eq!(app(&mut window).account, Some(nick("Steve")));
    assert_eq!(accounts::load(&paths).0.len(), 3);
    close(window);
}

#[test]
fn the_server_offers_the_account_that_is_already_here() {
    let mut window = open("contas-realms", (1280.0, 800.0));
    add(&mut window, &[eternal("Bia", "segredo-bia-1"), Account::Nickname("Steve".into())]);
    window.get_by_role_and_label(Role::Tab, "Eternal Realms").click();
    window.run_steps(6);
    window.get_by_role_and_label(Role::Button, "JOGAR").click();
    window.run_steps(6);
    assert!(window.query_by_role_and_label(Role::RadioButton, "Bia, Conta Eternal").is_some());
    assert!(window.query_by_role_and_label(Role::PasswordInput, "Senha").is_none());
    window.get_by_role_and_label(Role::Button, "Entrar com outra conta").click();
    window.run_steps(6);
    assert!(window.query_by_role_and_label(Role::PasswordInput, "Senha").is_some());
    assert!(app(&mut window).play.is_none());
    close(window);
}

/// The versions screen with these installations: name and version.
fn versions_with(name: &str, size: (f32, f32), games: &[(&str, &str)]) -> Window<'static> {
    let mut window = open(name, size);
    let app = app(&mut window);
    for (name, version) in games {
        Instance::create(&app.paths, name, version, None, None, "praia").unwrap();
    }
    app.reload_instances();
    app.screen = Screen::Versions;
    window.run();
    window
}

#[test]
fn a_version_opens_from_its_row() {
    let mut window = versions_with("jogar-na-lista", (1040.0, 640.0), &[("Casa", "1.21.11"), ("PvP", "1.8.9")]);
    for name in ["PvP", "Casa"] {
        click(&mut window, Role::Button, &format!("Jogar: {name}"));
        let app = app(&mut window);
        assert_eq!(app.instances[app.selected].name, name);
        // Nobody signed in, so the launcher asks who it is and keeps the game for later.
        let pending = app.dialog.take().and_then(|dialog| dialog.pending);
        assert_eq!(pending.map(|pending| pending.instance.name).as_deref(), Some(name));
        window.run();
    }
    // One game at a time, and the open one cannot be removed.
    let app = app(&mut window);
    let id = app.instances.iter().find(|instance| instance.name == "Casa").unwrap().id.clone();
    app.play = Some(crate::play::Play { instance: id, task: Default::default(), open: true, leave: false });
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::Button, "Aberto: Casa").is_some());
    assert!(window.query_by_role_and_label(Role::Button, "Remover Casa").is_none());
    window.get_by_role_and_label(Role::Button, "Jogar: PvP").click();
    window.run_steps(4);
    assert!(self::app(&mut window).dialog.is_none());
    close(window);
}

#[test]
fn horizon_goes_to_the_shelf_and_says_what_it_needs() {
    let mut window = open("horizon", (1040.0, 640.0));
    click(&mut window, Role::Tab, "Versões");
    click(&mut window, Role::ListBoxOption, "Minecraft Horizon");
    click(&mut window, Role::Button, "Criar instalação");
    let made = app(&mut window).current().unwrap();
    assert_eq!((made.name.as_str(), made.horizon, made.description().as_str()), ("Minecraft em Rust", true, "Horizon em Rust"));
    // Its row is the one of Horizon, not the one of the Minecraft it follows.
    click(&mut window, Role::Tab, "Versões");
    assert!(window.query_by_role_and_label(Role::Button, "Jogar: Minecraft em Rust").is_some());
    app(&mut window).open_instance(&made.id);
    window.run();
    assert!(window.query_by_role_and_label(Role::Switch, "Memória automática").is_none());
    assert!(window.query_by_role_and_label(Role::Button, "Procurar atualização").is_some());

    // While Horizon waits for the browser, the code stays on the screen until it is cancelled.
    let task = std::sync::Arc::new(Task::default());
    let app = app(&mut window);
    app.play = Some(Play { instance: made.id, task: task.clone(), open: false, leave: false });
    app.code = Some(DeviceCode { address: "https://www.microsoft.com/link".into(), code: "ABCD1234".into() });
    window.run_steps(8);
    window.get_by_role_and_label(Role::Button, "Cancelar").click();
    window.run_steps(8);
    assert!(task.is_cancelled() && window.query_by_role_and_label(Role::Button, "Copiar código").is_none());
    close(window);
}

#[test]
fn a_version_is_removed_from_its_row() {
    let mut window = versions_with("remover-na-lista", (1040.0, 640.0), &[("Casa", "1.21.11"), ("PvP", "1.8.9")]);
    click(&mut window, Role::Button, "Remover PvP");
    assert_eq!(app(&mut window).instances.len(), 2);
    // Going on to something else drops the question.
    click(&mut window, Role::ListBoxOption, "Minecraft 1.21.11");
    assert!(window.query_by_role_and_label(Role::Button, "Remover?").is_none());
    click(&mut window, Role::Button, "Remover PvP");
    click(&mut window, Role::Button, "Remover?");
    let app = app(&mut window);
    assert_eq!(app.instances.iter().map(|instance| instance.name.as_str()).collect::<Vec<_>>(), ["Casa"]);
    assert_eq!(app.screen, Screen::Versions);
    assert_eq!(std::fs::read_dir(app.paths.trash()).unwrap().count(), 1, "vai para a lixeira do launcher");
    assert!(window.query_by_role_and_label(Role::Button, "Jogar: PvP").is_none());
    close(window);
}

#[test]
fn installations_of_the_same_version_are_told_apart() {
    let mut window = versions_with("varias-na-lista", (1040.0, 640.0), &[("PvP", "1.8.9"), ("Skyblock", "1.8.9")]);
    assert!(window.query_by_role_and_label(Role::Button, "Jogar: PvP").is_none());
    click(&mut window, Role::Button, "2 instalações do Minecraft 1.8.9");
    click(&mut window, Role::Button, "Remover PvP");
    click(&mut window, Role::Button, "Remover?");
    assert_eq!(app(&mut window).instances.len(), 1);
    // With only one left, the row itself plays it.
    click(&mut window, Role::Button, "Jogar: Skyblock");
    let pending = app(&mut window).dialog.take().and_then(|dialog| dialog.pending);
    assert_eq!(pending.map(|pending| pending.instance.name).as_deref(), Some("Skyblock"));
    close(window);
}

#[test]
fn a_notice_does_not_cover_the_buttons() {
    for (size, screen, button) in [
        ((1040.0, 640.0), Screen::Settings(4), "Salvar para enviar"),
        ((1280.0, 800.0), Screen::Settings(4), "Salvar para enviar"),
        ((1040.0, 640.0), Screen::Versions, "Criar instalação"),
        ((1040.0, 640.0), Screen::Skins, "Entrar para usar"),
    ] {
        let mut window = open("aviso", size);
        app(&mut window).screen = screen;
        app(&mut window).say_with_log("O Minecraft fechou com erro (1). O driver da placa de vídeo falhou.", String::new());
        window.run();
        let notice = window.get_by_role_and_label(Role::Button, "Fechar aviso").rect();
        let button = window.get_by_role_and_label(Role::Button, button).rect();
        assert!(notice.right() + 4.0 < button.left(), "{size:?}: {notice:?} {button:?}");
        close(window);
    }
}

#[test]
fn refuses_a_nickname_the_game_would_refuse() {
    let mut window = open("nick-errado", (1280.0, 800.0));
    app(&mut window).dialog = Some(Dialog::account(None, false, None));
    window.run();
    window.get_by_role_and_label(Role::TextInput, "Seu nick").click();
    window.run();
    window.get_by_role_and_label(Role::TextInput, "Seu nick").type_text("joão silva");
    window.run();
    window.key_press(Key::Enter);
    window.run();
    click(&mut window, Role::Button, "Usar este nick");
    assert!(app(&mut window).account.is_none());
    window.key_press(Key::Escape);
    window.run();
    assert!(app(&mut window).dialog.is_none());
    close(window);
}

#[test]
fn creates_an_installation_with_mods_and_removes_it() {
    let mut window = open("criar", (1280.0, 800.0));
    click(&mut window, Role::Button, "Nova instalação");
    click(&mut window, Role::RadioButton, "Forge"); // 1.21.11 has no Forge here: nothing happens.
    assert!(app(&mut window).browse.loader.is_none());
    click(&mut window, Role::ListBoxOption, "Minecraft 1.8.9");
    click(&mut window, Role::RadioButton, "Forge");
    click(&mut window, Role::RadioButton, "Cenário Nether");
    click(&mut window, Role::Button, "Criar instalação");
    let shelf = app(&mut window).instances.clone();
    assert_eq!(app(&mut window).screen, Screen::Home);
    assert_eq!(
        (shelf.len(), shelf[0].name.as_str(), shelf[0].version.as_str(), shelf[0].cover.as_str()),
        (1, "Minecraft 1.8.9", "1.8.9", "nether")
    );
    assert_eq!(shelf[0].loader.as_ref().unwrap().kind, LoaderKind::Forge);

    let mods = shelf[0].game_dir(&app(&mut window).paths).join("mods");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("optifine.jar"), "").unwrap();
    click(&mut window, Role::Button, "Mods e ajustes");
    click(&mut window, Role::Switch, "optifine");
    assert!(mods.join("optifine.jar.disabled").exists());

    click(&mut window, Role::Button, "Remover instalação");
    assert_eq!(app(&mut window).instances.len(), 1, "o primeiro clique só pergunta");
    click(&mut window, Role::Button, "Remover mesmo?");
    assert!(app(&mut window).instances.is_empty());
    close(window);
}

#[test]
fn chooses_an_optimization_and_what_it_needs() {
    let mut window = open("otimizar", (1280.0, 800.0));
    click(&mut window, Role::Button, "Nova instalação");
    // Sodium is a Fabric mod, so it brings Fabric along.
    click(&mut window, Role::RadioButton, "Sodium");
    let browse = &app(&mut window).browse;
    assert_eq!((browse.loader, browse.boost), (Some(LoaderKind::Fabric), Some(BoostKind::Mods)));
    // OptiFine does not run on Fabric: the original game comes back.
    click(&mut window, Role::RadioButton, "OptiFine");
    let browse = &app(&mut window).browse;
    assert_eq!((browse.loader, browse.boost), (None, Some(BoostKind::OptiFine)));

    // With Forge, the version of Forge is the one OptiFine asks for.
    click(&mut window, Role::ListBoxOption, "Minecraft 1.8.9");
    click(&mut window, Role::RadioButton, "Sodium"); // There is none for 1.8.9: nothing happens.
    assert_eq!(app(&mut window).browse.boost, None);
    click(&mut window, Role::RadioButton, "OptiFine");
    click(&mut window, Role::RadioButton, "Forge");
    click(&mut window, Role::Button, "Criar instalação");
    let made = app(&mut window).instances[0].clone();
    assert_eq!(made.loader.as_ref().unwrap().version.as_deref(), Some("11.15.1.2318"));
    assert_eq!(made.boost, Some(Boost::optifine("OptiFine_1.8.9_HD_U_M5.jar")));

    // It can be changed later, on the installation's own screen.
    click(&mut window, Role::Button, "Mods e ajustes");
    click(&mut window, Role::RadioButton, "Nenhuma");
    assert_eq!(app(&mut window).instances[0].boost, None);
    click(&mut window, Role::RadioButton, "OptiFine");
    assert_eq!(app(&mut window).instances[0].boost.as_ref().unwrap().kind, BoostKind::OptiFine);
    close(window);
}

#[test]
fn only_the_server_asks_how_heavy_the_game_should_be() {
    let mut window = open("desempenho", (1280.0, 800.0));
    assert!(window.query_by_label("Equilibrado").is_none());
    click(&mut window, Role::Tab, "Eternal Realms");
    click(&mut window, Role::RadioButton, "Leve");
    assert_eq!(app(&mut window).profile.map(|profile| profile.name()), Some("Leve"));
    click(&mut window, Role::Tab, "Minecraft");
    assert!(window.query_by_label("Equilibrado").is_none());
    close(window);
}

#[test]
fn everything_stops_moving() {
    let mut window = open("parado", (1280.0, 800.0));
    for screen in [
        Screen::Versions,
        Screen::Skins,
        Screen::Realms(0),
        Screen::Realms(1),
        Screen::Realms(4),
        Screen::Settings(0),
        Screen::Settings(1),
        Screen::Home,
    ] {
        app(&mut window).screen = screen.clone();
        // `try_run` fails when the interface still asks for frames after 200 of them.
        assert!(window.try_run().is_ok(), "{screen:?} nunca para");
    }
    close(window);
}

#[test]
fn the_server_asks_for_its_account_before_opening() {
    let mut window = open("realms", (1280.0, 800.0));
    app(&mut window).account = Some(Account::Nickname("Steve".into()));
    click(&mut window, Role::Tab, "Eternal Realms");
    click(&mut window, Role::Button, "JOGAR");
    let app = app(&mut window);
    assert!(app.play.is_none());
    let dialog = app.dialog.as_ref().unwrap();
    assert_eq!(dialog.kind, 1);
    assert!(matches!(&dialog.pending, Some(Pending { instance, .. }) if instance.id == Instance::realms().id));
    close(window);
}

#[test]
fn the_menu_next_to_play_opens() {
    let mut window = open("menu", (1280.0, 800.0));
    click(&mut window, Role::Tab, "Eternal Realms");
    click(&mut window, Role::Button, "Mais opções");
    assert!(window.query_by_label("Abrir a pasta do jogo").is_some());
    assert!(window.query_by_label("Conferir e reparar arquivos").is_some());
    close(window);
}

#[test]
fn every_screen_fits_a_small_window() {
    let mut window = open("pequena", (1040.0, 640.0));
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    let instance = Instance::create(&paths, "Teste", "1.8.9", None, None, "praia").unwrap();
    app(&mut window).reload_instances();
    let screens = [
        Screen::Home,
        Screen::Versions,
        Screen::Instance(instance.id),
        Screen::Realms(0),
        Screen::Realms(1),
        Screen::Realms(2),
        Screen::Realms(3),
        Screen::Realms(4),
        Screen::Realms(5),
        Screen::Skins,
        Screen::Settings(0),
        Screen::Settings(1),
        Screen::Settings(2),
        Screen::Settings(3),
    ];
    for screen in screens {
        app(&mut window).screen = screen.clone();
        window.run();
        let play = window.get_by_role_and_label(Role::Button, "JOGAR").rect();
        assert!(play.right() <= 1040.0 && play.bottom() <= 640.0, "{screen:?}");
    }
    close(window);
}

#[test]
fn settings_are_kept_on_disk() {
    let mut window = open("config", (1280.0, 800.0));
    click(&mut window, Role::Button, "Configurações");
    click(&mut window, Role::RadioButton, "Continuar aberto");
    click(&mut window, Role::Tab, "Jogo");
    click(&mut window, Role::Switch, "Abrir em tela cheia");
    click(&mut window, Role::RadioButton, "1600 × 900");
    click(&mut window, Role::RadioButton, "4 GB");
    click(&mut window, Role::Tab, "Avançado");
    window.get_by_role_and_label(Role::TextInput, "Argumentos do Java").click();
    window.run();
    window.get_by_role_and_label(Role::TextInput, "Argumentos do Java").type_text("-XX:+UseZGC");
    window.run();
    click(&mut window, Role::RadioButton, "4");
    window.run();
    let saved = Settings::load(&app(&mut window).paths);
    assert_eq!(saved, app(&mut window).settings);
    assert_eq!((saved.after_launch, saved.fullscreen, saved.window), (AfterLaunch::Stay, true, (1600, 900)));
    assert_eq!((saved.memory, saved.java_arguments.as_str(), saved.downloads), (Some(4096), "-XX:+UseZGC", 4));
    close(window);
}

#[test]
fn the_log_of_the_game_opens_and_can_be_searched() {
    let mut window = open("registro", (1040.0, 640.0));
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    let instance = Instance::create(&paths, "Teste", "1.8.9", None, None, "praia").unwrap();
    let file = history::newest(&paths, &instance);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = "[21:04:10] [main/INFO]: Setting user: Steve\n[21:04:12] [main/ERROR]: Deu ruim\njava.lang.Error: x\n";
    std::fs::write(&file, text).unwrap();
    app(&mut window).reload_instances();
    click(&mut window, Role::Button, "Mais opções");
    window.get_by_label("Ver o registro do jogo").click();
    window.run_steps(4);
    assert_eq!(app(&mut window).screen, Screen::Settings(4));
    assert!(window.query_by_role_and_label(Role::ListBoxOption, "Setting user: Steve").is_some());
    window.get_by_role_and_label(Role::RadioButton, "Erros").click();
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::ListBoxOption, "Setting user: Steve").is_none());
    window.get_by_role_and_label(Role::ListBoxOption, "Deu ruim  (+1 linha)").click();
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::Button, "Fechar esta parte").is_some());
    close(window);
}

#[test]
fn each_time_a_game_opened_has_its_own_log() {
    let mut window = open("registros", (1040.0, 640.0));
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    let old = Instance::create(&paths, "Casa", "1.8.9", None, None, "praia").unwrap();
    let new = Instance::create(&paths, "Skyblock", "1.21.11", None, None, "ilhas").unwrap();
    for (instance, ok, text) in [(&old, true, "da casa"), (&new, false, "do skyblock")] {
        let (file, mut output) = history::create(&paths, instance, "Steve", 10).unwrap();
        writeln!(output, "[21:04:10] [main/INFO]: {text}").unwrap();
        history::close(&file, ok, "12 min", "código 1.");
    }
    app(&mut window).reload_instances();
    app(&mut window).open_log(Some(&new.id));
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::ListBoxOption, "do skyblock").is_some());
    window
        .get_by(|node| {
            node.role() == Role::ComboBox && node.label().is_some_and(|label| label.starts_with("Registro aberto: Skyblock, hoje"))
        })
        .click();
    window.run_steps(12);
    let row = |name: &'static str, end: &'static str| {
        move |node: &egui_kittest::kittest::AccessKitNode| {
            node.role() == Role::MenuItem && node.label().is_some_and(|label| label.starts_with(name) && label.ends_with(end))
        }
    };
    assert!(window.query_by(row("Skyblock", "1.21.11, Sem mods, Steve, Erro após 12 min")).is_some());
    window.get_by(row("Casa", "1.8.9, Sem mods, Steve, 12 min")).click();
    window.run_steps(12);
    assert!(window.query_by_role_and_label(Role::ListBoxOption, "da casa").is_some());
    close(window);
}

#[test]
fn the_last_visit_to_the_server_is_shown() {
    let mut window = open("ultima-vez", (1040.0, 640.0));
    let player = |name: &str, online| Player { rank: 1, name: name.into(), total_seconds: 7200, last_played: None, online };
    let app = app(&mut window);
    app.account = Some(Account::Nickname("Steve".into()));
    app.ranking = Load::Ready(vec![player("steve", false), player("Alex", true)]);
    // An older server says nothing about the last visit, so the player's own is asked for.
    assert_eq!(app.unseen().as_deref(), Some("Steve"));
    let seen = Seen { last_played: now(), total_seconds: 7200 };
    app.ranking = Load::Ready(vec![Player { last_played: Some(seen.last_played), ..player("steve", false) }, player("Alex", true)]);
    assert_eq!(app.unseen(), None);
    app.screen = Screen::Realms(4);
    window.run();
    let last = format!("steve, 2 h. Última vez: {}", seen.when().unwrap());
    assert!(last.contains("hoje, "), "{last}");
    assert!(window.query_by_role_and_label(Role::ListItem, &last).is_some());
    assert!(window.query_by_role_and_label(Role::ListItem, "Alex, 2 h. Jogando agora").is_some());
    close(window);
}

#[test]
fn the_players_mods_in_eternal_realms_turn_off_and_on() {
    let mut window = open("meus-mods", (1040.0, 640.0));
    let mods = app(&mut window).paths.realms_game().join("mods");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("minimapa.jar"), "").unwrap();
    std::fs::write(mods.join("create.jar"), "").unwrap();
    let file = ManifestFile { path: "mods/create.jar".into(), sha256: String::new(), size: Some(10), url: None };
    app(&mut window).manifest = Load::Ready(Manifest { files: vec![file] });
    click(&mut window, Role::Tab, "Eternal Realms");
    click(&mut window, Role::Tab, "Mods");
    assert!(window.query_by_role_and_label(Role::Switch, "create").is_none(), "os do servidor não têm chave");
    click(&mut window, Role::Switch, "minimapa");
    assert!(mods.join("minimapa.jar.disabled").exists());
    click(&mut window, Role::Switch, "minimapa");
    assert!(mods.join("minimapa.jar").exists() && mods.join("create.jar").exists());
    close(window);
}

#[test]
fn a_nickname_wears_a_skin_from_the_gallery() {
    let mut window = open("skins", (1040.0, 640.0));
    app(&mut window).account = Some(Account::Nickname("Steve".into()));
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    for (name, color) in [("Azul", 0x3050C0), ("Verde", 0x30A050)] {
        let png = crate::preview::sample_skin(0x202020, 0xC68E6A, color, color, false);
        skins::keep(&paths, &Skin::read(name, png).unwrap()).unwrap();
    }
    click(&mut window, Role::Tab, "Skins");
    for name in ["Azul", "Verde"] {
        click(&mut window, Role::RadioButton, &format!("Skin {name}"));
        window.get_by_role_and_label(Role::Button, "Usar esta skin").click();
        wait(&mut window, |app| app.wardrobe.worn().is_some_and(|worn| worn.skin.name == name));
        assert_eq!(skins::of_nickname(&paths, "Steve").unwrap().name, name);
    }
    // The arms belong to the skin and the change is remembered.
    click(&mut window, Role::RadioButton, "Finos");
    assert!(skins::gallery(&paths).iter().any(|skin| skin.name == "Verde" && skin.slim));
    // The same gallery is on the other side.
    click(&mut window, Role::Tab, "Eternal Realms");
    click(&mut window, Role::Tab, "Skins");
    assert!(window.query_by_role_and_label(Role::RadioButton, "Skin Azul").is_some());
    close(window);
}

#[test]
fn captures_open_one_after_the_other() {
    let mut window = open("capturas", (1040.0, 640.0));
    let folder = app(&mut window).paths.realms_game().join("screenshots");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["a.jpg", "b.jpg"] {
        std::fs::write(folder.join(name), crate::art::SCENES[0].2).unwrap();
    }
    click(&mut window, Role::Tab, "Eternal Realms");
    window.get_by_role_and_label(Role::Tab, "Capturas").click();
    let ready = |app: &App| app.pictures.ready() >= 2;
    wait(&mut window, ready);
    let first = window.get_all_by_label_contains("Captura ").next().unwrap();
    first.click();
    window.run_steps(4);
    window.get_by_role_and_label(Role::Button, "Próxima").click();
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::Button, "Próxima").is_none() && window.query_by_label("Anterior").is_some());
    // Nothing goes to the group with a single click.
    window.get_by_role_and_label(Role::Button, "Compartilhar").click();
    window.run_steps(4);
    assert!(window.query_by_role_and_label(Role::Button, "Mostrar ao grupo?").is_some());
    close(window);
}

#[test]
fn an_installation_changes_its_name_and_picture() {
    let mut window = open("ajustes", (1280.0, 800.0));
    let paths = Paths { data: app(&mut window).paths.data.clone() };
    Instance::create(&paths, "Teste", "1.8.9", None, None, "praia").unwrap();
    app(&mut window).reload_instances();
    window.run();
    click(&mut window, Role::Button, "Mods e ajustes");
    click(&mut window, Role::RadioButton, "Ajustes");
    window.get_by_role_and_label(Role::TextInput, "Nome da instalação").click();
    window.run();
    window.get_by_role_and_label(Role::TextInput, "Nome da instalação").type_text(" dois");
    window.run();
    window.key_press(Key::Enter);
    window.run();
    click(&mut window, Role::RadioButton, "Cenário Nether");
    click(&mut window, Role::RadioButton, "Janela");
    let saved = &Instance::list(&paths)[0];
    assert_eq!((saved.name.as_str(), saved.cover.as_str(), saved.fullscreen), ("Teste dois", "nether", Some(false)));
    close(window);
}

/// Downloads and opens the real game from the JOGAR button. Needs internet, a display and
/// `ETERNAL_DATA_DIR`; close the game to finish:
/// `cargo test -p eternal-launcher -- --ignored plays_for_real`
#[test]
#[ignore = "abre o Minecraft de verdade"]
fn plays_for_real() {
    assert!(std::env::var_os("ETERNAL_DATA_DIR").is_some(), "defina ETERNAL_DATA_DIR para não mexer na sua pasta de verdade");
    let mut window: Window = Harness::builder().with_size(vec2(1280.0, 800.0)).build_ui_state(
        |ui, state| match state {
            Some(app) => App::show(app, ui),
            None => *state = Some(App::new(ui.ctx(), Paths::system())),
        },
        None,
    );
    let wait = |window: &mut Window, what: &str, seconds: u64, done: fn(&App) -> bool| {
        let started = std::time::Instant::now();
        while !done(app(window)) {
            assert!(started.elapsed().as_secs() < seconds, "demorou demais: {what}");
            std::thread::sleep(std::time::Duration::from_millis(100));
            window.step();
        }
        println!("{what}: {:.1}s", started.elapsed().as_secs_f32());
    };
    wait(&mut window, "lista de versões", 60, |app| !app.instances.is_empty());
    app(&mut window).account = None;
    app(&mut window).settings.window = (640, 360);
    window.step();
    window.get_by_role_and_label(Role::Button, "JOGAR").click();
    window.run_steps(3);
    window.get_by_role_and_label(Role::TextInput, "Seu nick").click();
    window.run_steps(2);
    window.get_by_role_and_label(Role::TextInput, "Seu nick").type_text("Teste_UI");
    window.run_steps(2);
    window.get_by_role_and_label(Role::Button, "Jogar com este nick").click();
    window.run_steps(3);
    assert!(app(&mut window).play.is_some(), "o botão não começou a abrir o jogo");
    wait(&mut window, "jogo aberto", 600, |app| app.play.as_ref().is_none_or(|play| play.open));
    wait(&mut window, "jogo fechado", 600, |app| app.play.is_none());
    let notice = app(&mut window).notice.as_ref().map(|notice| notice.text.clone());
    assert_eq!(notice, None);
    assert!(app(&mut window).instances.iter().any(|instance| instance.last_played.is_some()));
}
