//! Installs and opens a version from the terminal, for tests:
//! `ETERNAL_DATA_DIR=/tmp/x cargo run --example play -- 1.21.1 fabric --seconds 40`

use eternal_core::account::Account;
use eternal_core::boost::BoostKind;
use eternal_core::instance::Instance;
use eternal_core::journal::{self, Detail};
use eternal_core::launch::{self, Options};
use eternal_core::paths::Paths;
use eternal_core::task::Task;
use eternal_core::versions::LoaderKind;
use eternal_core::{install, modrinth, platform, versions};
use std::time::{Duration, Instant};

fn main() -> eternal_core::Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if std::env::var_os("ETERNAL_DATA_DIR").is_none() {
        return Err(eternal_core::Error::msg("Defina ETERNAL_DATA_DIR para não mexer na sua pasta de verdade."));
    }
    let paths = Paths::system();
    println!("registro em {}", journal::start(&paths, Detail::Everything, 50)?.display());
    eternal_core::log::info!(target: "launcher", "{}", journal::introduce(&paths));
    let version = arguments.first().map_or("1.21.1", String::as_str);
    let instance = if version == "realms" {
        Instance::realms()
    } else {
        let wanted = arguments.get(1).map_or("", String::as_str);
        let boosted = arguments.iter().skip_while(|a| *a != "--boost").nth(1).map_or("", String::as_str);
        let id = format!("teste-{version}-{wanted}-{boosted}");
        if let Some(saved) = Instance::list(&paths).into_iter().find(|instance| instance.id == id) {
            return run(&paths, saved, &arguments);
        }
        let entry = versions::load(&paths)?.into_iter().find(|entry| entry.id == version);
        let entry = entry.ok_or_else(|| eternal_core::Error::msg("Versão desconhecida."))?;
        let kind = LoaderKind::ALL.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(wanted));
        let boost = match arguments.iter().position(|a| a == "--boost").and_then(|i| arguments.get(i + 1)).map(String::as_str) {
            Some("optifine") => Some(BoostKind::OptiFine),
            Some("mods") => Some(BoostKind::Mods),
            _ => None,
        };
        let (loader, boost) = entry.pair(kind, boost);
        println!("loader {loader:?}, otimização {boost:?}");
        Instance { id, name: "Teste".into(), version: entry.id, loader, boost, ..Instance::realms() }
    };
    run(&paths, instance, &arguments)
}

fn run(paths: &Paths, mut instance: Instance, arguments: &[String]) -> eternal_core::Result<()> {
    let value = |name: &str| arguments.iter().position(|a| a == name).and_then(|i| arguments.get(i + 1));
    let task = Task::default();
    let started = Instant::now();
    let prepared = std::thread::scope(|scope| {
        let job = scope.spawn(|| install::prepare(paths, &mut instance, arguments.iter().any(|a| a == "--repair"), &task));
        let mut last = String::new();
        while !job.is_finished() {
            let progress = task.progress();
            if progress.label != last {
                println!("[{:>5.1}s] {}", started.elapsed().as_secs_f32(), progress.label);
                last = progress.label;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        job.join().unwrap()
    })?;
    println!("[{:>5.1}s] pronto: {} com {}", started.elapsed().as_secs_f32(), prepared.profile.id, prepared.java.display());
    let identity = Account::Nickname(value("--nick").cloned().unwrap_or_else(|| "Steve".into())).identity(paths, &task)?;
    let options = Options {
        memory: (512, 3072),
        window: (640, 360),
        fullscreen: false,
        destination: None,
        java_arguments: launch::java_arguments(value("--java").map_or("", String::as_str))?,
        ahead: arguments.iter().any(|a| a == "--ahead"),
        debug: arguments.iter().any(|a| a == "--debug"),
        logs: 10,
        language: value("--lang").map(|text| if text == "en" { "en_US" } else { "pt_BR" }),
    };
    if arguments.iter().any(|a| a == "--dry") {
        println!("{}", launch::arguments(paths, &instance, &prepared, &identity, &options)?.join("\n"));
        return Ok(());
    }
    if let Some(name) = value("--mod") {
        let found = modrinth::search(&instance, name)?;
        let project = found.first().ok_or_else(|| eternal_core::Error::msg("Nenhum mod encontrado."))?;
        let files = modrinth::install(paths, &instance, &project.project_id, &task)?;
        println!("{} resultados; {} instalado com {} arquivo(s)", found.len(), project.title, files.len());
        instance.mods(paths).iter().for_each(|entry| println!("  {}", entry.file));
        return Ok(());
    }
    // Quiet while testing: only written when the game never ran here.
    let game_options = instance.game_dir(paths).join("options.txt");
    if !game_options.exists() && options.language.is_none() {
        platform::write_atomic(&game_options, b"soundCategory_master:0.0\nsound:0.0\nmusic:0.0\npauseOnLostFocus:false\n")?;
    }
    let mut game = launch::start(paths, &instance, &prepared, &identity, &options)?;
    let limit = Duration::from_secs(value("--seconds").and_then(|text| text.parse().ok()).unwrap_or(40));
    let opened = Instant::now();
    while opened.elapsed() < limit {
        if let Some(ending) = game.finished() {
            println!("o jogo fechou sozinho em {:.1}s, {ending:?}, registro em {}", opened.elapsed().as_secs_f32(), game.log.display());
            std::process::exit(2);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    game.kill();
    println!("o jogo ficou aberto por {limit:?}; registro em {}", game.log.display());
    Ok(())
}
