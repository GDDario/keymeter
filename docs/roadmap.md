# Roadmap

## Phase 1 — independent Rust collector

1. **Foundation (done):** workspace, contributor rules, architecture, ADRs, testing conventions, quality gates, and one synthetic keypress → daily aggregate → SQLite → retrieval slice. No native capture.
2. **Domain and SQLite (partial: mouse totals done; hourly and history pending):** remaining keyboard/mouse metrics, deterministic hourly and daily rules, historical queries, migrations, and boundary tests. Preserve privacy and bounded storage writes.
3. **Linux monitoring (implemented; validated on a virtual X server):** evaluate and implement XInput2 on Xubuntu X11; define native normalization, repeat/multi-device/scroll/motion semantics, bounded queue, and adapter contracts. Validate real X11 integration; document unsupported Wayland.
4. **Lifecycle (partial: pause/resume/stop, single instance, periodic persistence, signal shutdown done):** per-user start/pause/resume/stop, single instance, periodic persistence, graceful signal shutdown, date/timezone transitions, suspend/resume, failure recovery, and resource measurements. Monitoring controls must exist before real collection is released.
5. **Windows:** supported native APIs, shared contracts, Windows builds/tests, installation requirements, and permission review.
6. **IPC:** secure versioned local sockets/pipes, controls/statistics, reconnection, access restriction tests, and independent execution validation.

Milestones are incremental; add no speculative production implementations for later milestones. Foundation delivery does not mean the collector is a background monitoring service.

### Linux distribution compatibility backlog

Target support for three Linux distribution families. Validate each family separately in an X11 session:

- **Debian:** test Debian and Xubuntu.
- **Fedora:** test Fedora.
- **Arch:** test Arch Linux.

For each family, verify dependency installation, release builds, keyboard and mouse capture, pause and stop controls, and SQLite persistence. Fix distribution-specific compatibility issues and document tested versions, setup steps, and known limitations.

## Phase 2 — explicitly deferred

Initialize Tauri 2/React/strict TypeScript/Vite only when authorized. Add controlled collector IPC, design system/accessibility, dashboard/history, settings, tray, export, themes, frontend/desktop tests, and cross-platform packaging. The GUI must never access SQLite or reproduce domain rules. Closing it must leave the collector running.
