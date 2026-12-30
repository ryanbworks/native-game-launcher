# The Rust launcher (4.0, in development)

The next launcher runs on Windows and Linux and opens every version of Minecraft, not
only the server's modpack. It lives in `crates/` and does not touch the C++ launcher in
[`legacy/`](../legacy/README.md), which stays the released one until this one replaces it.

| Crate | What it does |
| --- | --- |
| `eternal-core` | Everything without a window: versions, downloads, Java, mod loaders, accounts, launching, the server's modpack, Modrinth |
| `eternal-launcher` | The interface, drawn with [egui](https://github.com/emilk/egui) over OpenGL |

## Build and test

```sh
cargo run -p eternal-launcher
cargo test --workspace
cargo clippy --workspace --all-targets
```

On Windows, use the MSVC toolchain. If your default is the GNU one, add
`+stable-x86_64-pc-windows-msvc` after `cargo`. On Linux a C compiler is enough; X11 or
Wayland and OpenGL are loaded when the program starts.

`ETERNAL_DATA_DIR` moves the whole data folder. Set it while developing, so tests never
touch your own worlds and account. A folder called `dados` next to the program does the
same, for portable use. Otherwise:

| System | Default folder |
| --- | --- |
| Windows | `%APPDATA%\.eternal-launcher` (the same as the C++ launcher) |
| Linux | `$XDG_DATA_HOME/eternal-launcher` or `~/.local/share/eternal-launcher` |

Two tools help with changes:

```sh
# Draws every screen with sample data into PNG files.
# `small` uses the smallest window and `film` keeps the first frames of every transition.
# `tempos.txt` says how long the frames of each screen took.
cargo run -p eternal-launcher -- --render-preview screens
# Installs and opens a version from the terminal, for 40 seconds.
ETERNAL_DATA_DIR=/tmp/eternal cargo run -p eternal-core --example play -- 1.21.1 fabric --boost mods --seconds 40
```

## Optimization

Each installation can have one of two, chosen when it is created or later:

| Option | Where it works | What it installs |
| --- | --- | --- |
| OptiFine | Alone, with Forge, or with NeoForge where OptiFine asks for it | The newest build for that version, downloaded from optifine.net by the player's own launcher. Its license does not allow redistribution, so the launcher never ships it |
| Sodium | Fabric, Quilt and NeoForge; Forge gets Embeddium where it exists | Sodium and Iris (or Embeddium and Oculus) with Lithium, FerriteCore, ImmediatelyFast, Entity Culling and ModernFix, whichever exist for that version, from Modrinth |

With Forge, OptiFine brings the version of Forge listed on its own page. It does not run on
Fabric or Quilt by itself, and OptiFabric is only on CurseForge, which needs a key, so that
pair is not offered.

The Leve, Equilibrado and Máximo choice belongs to the server's modpack, whose mods the
launcher knows. Other installations get 4 GB of memory, or 6 GB with mods, never more than
60% of the computer.

## Horizon, the Minecraft in Rust

The first row of the versions is [Horizon](https://github.com/horizon-rust/horizon), the
game its community rewrote in Rust. `horizon.rs` downloads its official launcher from
GitHub, checks the SHA-256, and tells it what to do by its commands: sign in, install,
prepare, play and update. That launcher checks the signature of the game by itself.

- It needs a Microsoft account that owns the Java Edition, which Horizon checks at every
  start. Nicknames and Contas Eternal do not open it, and the launcher does not try to go
  around that.
- The account is Horizon's own. Only the code to type in the browser passes through here.
- Everything stays in the folder of the installation, so removing it takes all of it.
- Its mods, extra accounts and settings are in its own window, one button away.
- For now it only opens on Windows.

## Settings

They live in `settings.json`, shared with the C++ launcher, which ignores the names it does
not know. Only what changed is written, and every change goes to the log.

| Tab | What it has |
| --- | --- |
| Geral | What the launcher does when the game opens, the side it starts on, the size of the interface, animations, the data folder |
| Jogo | Full screen, size of the window, memory and first language of the game |
| Avançado | Arguments for Java, priority over other programs (Windows), downloads at the same time |
| Armazenamento | How much each part takes, and what can be cleaned |
| Registros | The logs |

An installation can have its own name, picture, screen, memory and Java arguments, in
Mods e ajustes.

## Logs

`logs/launcher-<date>.log` has one file for each time the launcher opened. Every line has
the time, the level and the area: launcher, config, conta, rede, arquivos, preparo, mods,
jogo or tela.

- Normal writes each step and every problem. Detalhado adds each request and how long it
  took. Tudo adds each file.
- Jogo detalhado makes the game write what it only tells developers, which helps to find
  the mod that breaks it.
- The Registros tab follows the launcher, the games and the installers as they write, with
  a filter by level and a search.
- Each time a game opens it gets a log of its own, `launcher-console-<date>.log` in the
  `logs` of the installation, which begins with the installation, the version and who played
  and ends with how long it lasted. The list groups them by day.
- The log of the launcher says which games were opened in it, and shows where each begins.
- Sessões guardadas is how many logs stay, of the launcher and of each installation.
- Salvar para enviar puts the logs, the last crash and a description of the computer in one
  `.zip`. Sessions, tokens and the name of the player's folder are taken out, on disk and
  in what is copied.
- When the game closes by itself, the launcher says the code and, when the logs tell, the
  reason.

## Skins

The gallery is the `skins` folder, the same one the C++ launcher uses, and is on both sides.
A skin comes from a PNG, from anybody's nickname, from the group or from the server's
catalog. Who sees it depends on the account:

| Account | Where the skin goes | Who sees it |
| --- | --- | --- |
| Conta Eternal | The group's account server | Everybody in Eternal Realms |
| Conta Microsoft | Mojang | Everybody |
| Nickname | Nowhere: `local_skin.rs` answers the game on this computer while it is open | Only the player |

For the nickname, the game asks a small server at 127.0.0.1 through
[authlib-injector](https://github.com/yushijinhun/authlib-injector). Its key is made for
each session, because the game refuses skins without a signature. The launcher has to stay
open for it, so it hides instead of closing.

## Eternal Realms

- Mods shows the player's own beside the server's. The player's can be turned off, removed
  and added from a file or from Modrinth. The launcher tells them apart by the server's list
  and by `mods/.eternal-managed-mods`, and never touches the player's.
- One request brings the whole ranking, with when each player was last there. Only a player
  outside of it, or an older server, needs a second one, about the player's own name.
- The skins of the group stay in `cache/group` and are checked again after six hours.
- Capturas shows the pictures taken with F2, to copy, delete and share, and the group's
  gallery. Sharing always asks twice. The token that takes a picture back stays in
  `state.json`.
- What the player deletes goes to the system's recycle bin.

## Look and movement

- The logo is a flame that never goes out, fed by a block. `assets/logo.svg` is the master;
  `logo-small.svg` has a bigger block and is what `eternal.ico` uses up to 32 pixels.
- `theme.rs` holds the colors. Each side has its own ground: moss for Minecraft, obsidian
  for Eternal Realms. A test checks that every text can be read over every ground.
- `widgets.rs` draws the shapes: straight edges, corners cut in square steps, buttons that
  are keys standing on their own side. The typeface is Archivo, with its expanded cut only
  for names and titles.
- `motion.rs` is the only place that moves things. Movements last 70 to 450 ms, depend on
  elapsed time and not on frames, can be interrupted, and stop asking for frames when they
  arrive. A test checks that every screen comes to rest.
- Movement turns off with the switch in Configurações or with the animation setting of
  Windows.

## Accounts

| Account | Where it works |
| --- | --- |
| Nickname | Single player, local network and servers with `online-mode=false` |
| Conta Eternal | The same, plus the Eternal Realms server |
| Conta Microsoft | Servers that check the account with Mojang |

There can be several of each kind. The player's name, at the bottom left, opens the list:
one click changes who plays, and accounts are added and removed there. Playing on Eternal
Realms with a nickname offers the Contas Eternal already on this computer.

The nickname gives the same offline UUID the game itself would, so worlds keep the
player's inventory. Each nickname has its own inventory and its own skin.

`account/accounts.json` keeps the list and which one is in use. Sessions are sealed with
DPAPI on Windows and readable only by their owner on Linux. The account in use is also
written the way the C++ launcher reads it, so both can share a folder. A Microsoft session
is renewed by itself when it is about to end. Removing a Conta Eternal also ends its session
on the server.

## Not here yet

Compared with the C++ launcher: self-update, sharing skins with the group, achievements,
importing play time, choosing a password on the first access of an old player and the tray
icon.
