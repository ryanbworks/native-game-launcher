<div align="center">

<img src="crates/eternal-launcher/assets/logo.svg" width="112" alt="">

# Eternal Launcher

**A Minecraft launcher, written twice: first in C++20 and the raw Win32 API,
now in Rust.**

[![Rust launcher](https://github.com/ryanbworks/native-game-launcher/actions/workflows/rust.yml/badge.svg?branch=master)](https://github.com/ryanbworks/native-game-launcher/actions/workflows/rust.yml)
[![Legacy launcher and server](https://github.com/ryanbworks/native-game-launcher/actions/workflows/build.yml/badge.svg?branch=master)](https://github.com/ryanbworks/native-game-launcher/actions/workflows/build.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

![The Minecraft side of the Rust launcher](docs/images/minecraft.png)

</div>

## Two versions

| | [4.0, in Rust](docs/RUST.md) | [3.x, in C++](legacy/README.md) |
| --- | --- | --- |
| Status | In development | Released, kept as the legacy version |
| Code | [`crates/`](crates) | [`legacy/`](legacy) |
| Opens | Every version of Minecraft, and the group's modpack | The group's modpack, and 1.8.9 |
| Interface | egui over OpenGL, with its own shapes and motion | GDI+ and Win32 controls, drawn by hand |
| Systems | Windows, with Linux in the same code | Windows x64 |
| Size | About 16,000 lines of Rust | About 12,000 lines of C++, no third-party libraries |
| Download | Build from source | [Latest release](https://github.com/ryanbworks/native-game-launcher/releases/latest) |

Both have a home for the same private modded server, and share the Python services in
[`server/`](server/INSTALL.md): play time, ranking, gallery and the list of mods. The
interfaces are in Brazilian Portuguese; the code and docs are in English.

## The Rust launcher

![Choosing a version, a mod loader and an optimization](docs/images/versions.png)

- **Every version.** Releases, snapshots, betas and alphas from Mojang's own list, with
  Fabric, Forge, NeoForge or Quilt, and OptiFine or Sodium where they exist.
- **Several accounts.** Nicknames for offline play, the group's own accounts and Microsoft,
  each with its skin, changed with one click.
- **A side for the server.** News, ranking, screenshots, a skin gallery and the player's
  own mods beside the server's.
- **Logs that say what happened.** One file for each time a game opened, grouped by day,
  with the version, the player and how it ended.
- **No window in the core.** `eternal-core` downloads, checks, installs and launches;
  `eternal-launcher` only draws. The tests use both without opening Minecraft.

![The Eternal Realms side](docs/images/eternal-realms.png)

```sh
cargo run -p eternal-launcher
cargo test --workspace
```

More in [docs/RUST.md](docs/RUST.md).

## The C++ launcher

[![The home screen of the C++ launcher](legacy/docs/images/main-interface.png)](legacy/README.md)

The first Eternal Launcher is one portable executable without frameworks or a web runtime,
and it still gets fixes. What is worth a look:

- **A renderer on GDI+** that repaints only what changed, over real Win32 controls, so
  keyboard and focus work natively. → [Design](legacy/docs/DESIGN.md)
- **Signed self-update with rollback.** RSA-PSS signatures, and the old version comes back
  if the new one does not start. → [AutoUpdate](legacy/docs/AUTOUPDATE.md)
- **Verified, cancellable installation**, with parallel downloads over asynchronous WinHTTP.
  → [Installation tracking](legacy/docs/INSTALLATION_TRACKING.md)
- **Release automation** that builds, tests, signs and publishes from GitHub Actions.
  → [Publishing](server/GITHUB_ACTIONS.md)

The full tour, with architecture, tests and build steps, is in
**[legacy/README.md](legacy/README.md)**.

## Repository

```text
crates/           The Rust launcher: eternal-core and eternal-launcher
legacy/           The C++ launcher, with its tests, tools and docs
server/           Python services for both, with their deployment scripts
news/             The news both launchers show
docs/             The Rust launcher, the file server and privacy
infrastructure/   NGINX configuration
```

[Changelog](CHANGELOG.md) · [Privacy](docs/PRIVACY.md)

## License

[MIT](LICENSE). Minecraft is a trademark of Mojang Studios; this project is not
affiliated with or endorsed by Mojang or Microsoft.
