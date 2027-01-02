# KeyMeter

Offline-first, privacy-focused keyboard and mouse activity statistics. Linux X11 and Windows are supported today. Linux Wayland is a planned target, subject to a feasibility investigation. Store aggregates only: no characters, key sequences, clipboard, screenshots, window contents, or remote activity transmission.

## Current scope

The Rust collector counts keyboard and mouse activity on Linux X11 and Windows and stores UTC daily totals in SQLite: keypresses, clicks, scroll steps, and pointer distance in device units. A command line starts it in the background, pauses, resumes, stops, and shows daily totals; one monitor runs per user. Hourly metrics, autostart, IPC, and Wayland feasibility are future work. No Tauri application or frontend dependencies are initialized.

## Repository

```text
apps/collector/src/
  domain/          Pure metrics and invariants
  application/     Event processing and repository port
  infrastructure/  SQLite, migrations, storage location
  host/            Per-platform process setup for the executable
  platform/        Linux XInput2 and Windows Raw Input adapters
  lib.rs           Testable library target
  main.rs          Executable composition root
apps/collector/tests/  Real SQLite and CLI integration tests
apps/desktop/          Phase 2 documentation only
docs/                  Architecture, conventions, testing, roadmap, ADRs
crates/                Reserved for justified shared crates
scripts/               Reserved for useful automation
```

## Build and verify

Install stable Rust with rustfmt and Clippy, plus a C compiler/toolchain for bundled SQLite (on Xubuntu: `build-essential`; on Windows: Visual Studio 2022 or its Build Tools with **Desktop development with C++**, which includes the Windows SDK). On Windows, `winget install Rustlang.Rustup` installs Rust. No system SQLite or X11 development package, Node, webview, Tauri, elevated privileges, or `/dev/input` access is needed.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
```

For reproducible Cargo operations add `--locked`; when all dependencies are cached, `--offline` also works. These gates are verified on Linux and Windows; native-session tests need their respective environments. Rust 1.85 is the declared edition baseline, not a claim that minimum-version builds were tested.

## Install a package

Packages for x86_64 will be on the [GitHub Releases page](https://github.com/GDDario/keymeter/releases) once the first version is published. None of them starts the monitor or configures automatic startup: run `keymeter start` yourself, also after an upgrade. All of them keep your statistics when removed; the [data location](#run-the-synthetic-slice) is described below.

- **Windows:** run `keymeter-<version>-windows-x86_64-setup.exe`. It installs for the current user without elevation and, unless you clear the option, adds `keymeter` to your PATH. Run a newer setup to upgrade, and remove KeyMeter in the Windows installed apps. Both stop a running monitor first and do not go on if its final save is not confirmed.
- **Debian and Ubuntu:** `sudo apt install ./keymeter_<version>-1_amd64.deb`, also to upgrade. Remove with `sudo apt remove keymeter`.
- **Fedora:** `sudo dnf install ./keymeter-<version>-1.x86_64.rpm`, also to upgrade. Remove with `sudo dnf remove keymeter`.
- **AppImage:** `chmod +x KeyMeter-<version>-x86_64.AppImage`, then use it in place of `keymeter`, as in `./KeyMeter-<version>-x86_64.AppImage start`. It needs FUSE. Without it, add `--appimage-extract-and-run` before the command; this can leave extracted directories in `/tmp`. Replace the file to upgrade and delete it to remove.

On Linux, run `keymeter stop` before upgrading or removing. Otherwise a running monitor goes on with the previous version until you stop it or sign out.

## Monitor activity

```bash
cargo install --locked --path apps/collector   # puts keymeter on PATH
keymeter start            # count in the background
keymeter status           # running, paused, or stopped
keymeter stats            # today
keymeter stats --days 7   # last seven days
keymeter pause
keymeter resume
keymeter stop             # save and exit
```

Without installing, use `./target/release/keymeter` (`.\target\release\keymeter.exe` on Windows) after `cargo build --release`. `stats [YYYY-MM-DD] [--days N]` ends at the given day (default today) and covers up to 366 days. `monitor` runs in the foreground until Ctrl+C. A background monitor logs status and errors, never input events, to `monitor.log` beside the database.

Counts reach the database every 5 seconds. Days are UTC. On Linux only X11 works; Wayland sessions are refused. On Windows, run it as the signed-in user in a desktop session: no elevation, service, or installation is needed, and sessions without a desktop, such as SSH, are refused. See [capture semantics](docs/adr/0003-native-monitoring.md) for what each total means.

## Run the synthetic slice

```bash
cargo run -p keymeter-collector -- synthetic-keypress 2026-11-09T12:00:00Z --database /tmp/keymeter-demo/statistics.sqlite3
```

The first invocation prints `2026-11-09 keypresses=1`; repeating it adds another count. Use an explicit disposable database to keep synthetic statistics separate from real data. This command only injects an event. A timestamp must contain an RFC3339 offset; buckets always use its UTC day.

Without `--database`, use `directories::ProjectDirs::data_local_dir()` for `keymeter` plus `statistics.sqlite3` (Linux: `$XDG_DATA_HOME/keymeter/statistics.sqlite3`, normally `~/.local/share/keymeter/statistics.sqlite3`; Windows: `%LOCALAPPDATA%\keymeter\data\statistics.sqlite3`). New Unix directories/files use 0700/0600. Existing path permissions are not changed; custom paths should stay private and on a local filesystem. Windows files inherit the permissions of their directory: by default the user, SYSTEM, and Administrators, plus any account that other software has granted access to `%LOCALAPPDATA%`. KeyMeter does not restrict them further yet.

Pending aggregates exist only in memory until an explicit transactional flush. Normal completion flushes; forced termination can lose pending counts. Only committed totals are queried. No raw event records are stored. See [architecture](docs/architecture.md) for capacity, overflow, time, and durability contracts.

## Contributing and next steps

Read [AGENTS.md](AGENTS.md), [conventions](docs/conventions.md), [testing](docs/testing.md), and [ADRs](docs/adr/README.md). TDD is mandatory. Follow the [roadmap](docs/roadmap.md) for hourly and history rules, remaining lifecycle behavior, Windows validation, IPC, and the Wayland investigation. Wayland global monitoring is currently unsupported. Any future support must respect OS access restrictions and user consent. Phase 2 will add Tauri 2, React, strict TypeScript, and Vite only after authorization.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
