# 0008: Collector installers

Status: Accepted design direction; implementation pending.

## Context

Phase 1 needs official packages for the `keymeter` collector without a desktop application. The first release requires a project license and notices for statically linked dependencies; the repository has no license yet. Installers must preserve per-user statistics and the lifecycle in [ADR 0004](0004-independent-lifecycle.md).

## Decision

Package x86_64 only at first. Installers never start a monitor, install a service or enable autostart. They never remove or migrate statistics. Only the user deletes them; documentation gives their paths. Each platform has one release build, used unchanged by every package on that platform.

On Linux use a fully static `x86_64-unknown-linux-musl` binary for deb, rpm and AppImage. On 2027-01-01 on Ubuntu 24.04, current sources built with musl 1.2.4; the binary was static, wrote and read SQLite, and ran start, status, pause and stop. This avoids a glibc baseline for each distribution and package dependencies. Building against glibc on the oldest supported distribution was rejected.

Use `cargo-deb` and `cargo-generate-rpm`, reading metadata from Cargo.toml. Both install `/usr/bin/keymeter`, the license and notices. Their descriptions state that only X11 sessions work. No maintainer scripts: they run as root and cannot cleanly control each user's monitor. A running monitor keeps the old version until `keymeter stop` and `keymeter start`. Without `XDG_RUNTIME_DIR`, stop an older monitor with its original version before upgrading, as required by ADR 0004. Document stopping before removal.

Use `appimagetool` and the type 2 runtime, pinned by version and SHA-256. On 2027-01-01, runtime 20251108 and the then-current continuous build ran `start` from the temporary mount. The monitor inherited the runtime's keep-alive pipe, keeping the mount until `stop`. An [open runtime proposal](https://github.com/AppImage/type2-runtime/pull/138) changes pipe closure and could remove that mount while monitoring. Every runtime update must test capture, status and stop after starting the monitor and letting the launcher exit. Without FUSE, `--appimage-extract-and-run` also worked, but left extracted directories in `/tmp`.

On Windows use an MSVC release build with `-C target-feature=+crt-static`. The measured ordinary release build imports VCRUNTIME140.dll, which a computer without the Visual C++ Redistributable lacks; the static build does not. Use Inno Setup per user, with `PrivilegesRequired=lowest`, in `%LOCALAPPDATA%\Programs\KeyMeter`, without a UAC prompt. An optional task adds that directory to the user's PATH and uninstall undoes it. Upgrade and uninstall run `keymeter stop` first and do not proceed if the final save is not confirmed; Windows locks a running executable. WiX/MSI suits per-machine and managed deployment, which is not needed here; recent WiX binary releases have a maintenance fee for users who generate revenue. The Tauri bundler is for Phase 2.

Name the artifacts `keymeter-<version>-windows-x86_64-setup.exe`, `keymeter_<version>-1_amd64.deb`, `keymeter-<version>-1.x86_64.rpm`, `KeyMeter-<version>-x86_64.AppImage`, and `SHA256SUMS`.

A `v<version>` tag must match the Cargo version. Its workflow builds, tests, packages and installs every package on a clean system before creating a draft GitHub Release with artifacts, checksums and notes from `feat`, `fix` and `perf` commits. A person publishes the draft. Pull requests touching packaging run the same checks without publishing. Only the publishing job has write permission; pin actions by full SHA and pin tool versions.

## Consequences

For each package, acceptance on a clean system without Rust covers install, start, pause, resume, stop, stats, upgrade over an older version with statistics kept, and uninstall with installed files gone and statistics kept. Test Linux on Debian stable, Ubuntu LTS and Fedora using a virtual X server in CI. Real X11 desktop validation remains in the distribution issues. Test Windows with a silent install on the CI runner and a manual install on Windows 11.

Package repositories (APT, DNF, winget and Flathub), arm64 and automatic updates are outside this plan.
