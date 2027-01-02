# Roadmap

## Phase 1 — independent Rust collector

1. **Foundation (done):** workspace, contributor rules, architecture, ADRs, testing conventions, quality gates, and one synthetic keypress → daily aggregate → SQLite → retrieval slice. No native capture.
2. **Domain and SQLite (partial: mouse totals done; hourly and history pending):** remaining keyboard/mouse metrics, deterministic hourly and daily rules, historical queries, migrations, and boundary tests. Preserve privacy and bounded storage writes.
3. **Linux monitoring (implemented; validated on a virtual X server):** evaluate and implement XInput2 on Xubuntu X11; define native normalization, repeat/multi-device/scroll/motion semantics, bounded queue, and adapter contracts. Validate real X11 integration; document the current refusal of Wayland sessions.
4. **Lifecycle (partial: pause/resume/stop, single instance, periodic persistence, signal shutdown done):** per-user start/pause/resume/stop, single instance, periodic persistence, graceful signal shutdown, date/timezone transitions, suspend/resume, failure recovery, and resource measurements. Monitoring controls must exist before real collection is released.
5. **Windows (implemented; validated with injected input on Windows 11):** Raw Input capture, shared contracts, lifecycle controls, Windows builds/tests, installation requirements, and permission review. Known physical input, elevated windows, Remote Desktop, suspend, and real sign-out remain to be validated.
6. **IPC:** secure versioned local sockets/pipes, controls/statistics, reconnection, access restriction tests, and independent execution validation.
7. **Linux Wayland (planned, subject to feasibility).** Investigate xdg-desktop-portal interfaces and compositor-specific extensions for GNOME/Mutter, KDE/KWin, and wlroots-based compositors. For each option on each compositor, assess whether it can passively count global input without intercepting or altering it, what permissions and user consent it requires, which metrics it can provide (keypresses, clicks, scroll steps, and pointer distance), and its privacy impact. Require unprivileged operation within OS access restrictions, with no privileged evdev or `/dev/input` bypass, no collection of key identities, and no per-event records. Store only aggregates. Record the per-compositor outcome in a new ADR before writing adapter code, as required by [ADR 0003](adr/0003-native-monitoring.md) for a future permissioned path. Infeasibility is a valid outcome for any compositor. If the ADR approves a path, implement it behind the existing platform boundary, report unsupported compositors and unavailable metrics clearly, and validate approved paths in real Wayland sessions.
8. **Collector installers (in progress):** license, release builds, package metadata, and dependency notices are prepared. Implement the packages and release process in [ADR 0008](adr/0008-installers.md). Done means the license and dependency notices are available, each package passes the specified clean-system lifecycle, upgrade and uninstall checks, and a tested draft release is ready for a person to publish.

Milestones are incremental; add no speculative production implementations for later milestones. Foundation delivery does not mean the collector is a background monitoring service.

### Linux distribution compatibility backlog

Target support for three Linux distribution families. Validate each family separately in an X11 session:

- **Debian:** test Debian and Xubuntu.
- **Fedora:** test Fedora.
- **Arch:** test Arch Linux.

For each family, verify dependency installation, release builds, keyboard and mouse capture, pause and stop controls, and SQLite persistence. If the Wayland milestone approves support, also validate the approved compositor and metric combinations in real Wayland sessions for each family where they apply. Fix distribution-specific compatibility issues and document tested versions, setup steps, and known limitations.

## Phase 2 — explicitly deferred

Initialize Tauri 2/React/strict TypeScript/Vite only when authorized. Add controlled collector IPC, design system/accessibility, dashboard/history, settings, tray, export, themes, frontend/desktop tests, and packaging of the desktop application that builds on the collector installers. The GUI must never access SQLite or reproduce domain rules. Closing it must leave the collector running.
