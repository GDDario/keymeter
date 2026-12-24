# Repository Guidelines

## Scope and Stack

KeyMeter is an offline, privacy-focused keyboard and mouse activity meter. Native capture currently supports Linux X11. Windows and Linux Wayland are planned targets, with Wayland support subject to the Phase 1 feasibility decision. Use stable Rust, edition 2024, and SQLite. Phase 1 is an independent collector. Do not initialize Tauri, React, TypeScript, Vite, or frontend dependencies until Phase 2 is explicitly authorized.

## Organization and Architecture

Use the root Cargo workspace. `apps/collector` contains one package with a library and executable; `apps/desktop` is a documentation placeholder. Reserve `crates/` for demonstrated sharing needs and `scripts/` for useful automation; do not add speculative crates.

Follow pragmatic hexagonal architecture: domain has pure rules; application depends on domain and defines ports; infrastructure and platform implement those ports; the executable composes them. Domain and application must not import SQLite, native APIs, or UI frameworks. See [architecture](docs/architecture.md) and [ADRs](docs/adr/README.md).

## TDD and Rust Conventions

For every behavior, write a test, run it and confirm the intended failure, implement the minimum, rerun, then refactor and rerun relevant tests. Never write production behavior first. Use deterministic timestamps, synthetic input, and isolated persistence. Test domain rules, application use cases, real SQLite, adapter contracts, and native integrations at their appropriate boundaries. Ordinary tests must not need physical input. See [testing](docs/testing.md).

Use rustfmt, snake_case modules/functions, PascalCase types, strong types, cohesive modules, and explicit errors. No recoverable production `unwrap()`/`expect()`, global mutable state, unnecessary cloning, async runtime, or abstractions. Add comments only for necessary unsafe safety invariants; preserve existing comments. See [conventions](docs/conventions.md).

## Platform, Storage, and Privacy Rules

Isolate Linux XInput2 and Windows APIs behind conditionally compiled platform adapters. Never assume global input access on Wayland or bypass OS restrictions. Native callbacks must not block; use bounded queues and explicit overflow reporting.

Only the collector accesses SQLite. Use per-user storage, versioned transactional migrations, parameterized SQL, explicit batch transactions, and indexed queries. Never persist per-event records. Preserve pending aggregates on failed flushes. Define timestamp and durability semantics before changing them.

IPC is deferred: plan versioned Unix sockets/Windows named pipes with local access restrictions, structured errors, and reconnection. No public TCP or HTTP. GUI closure must not stop the collector.

Never capture or persist characters, key sequences, clipboard, screenshots, passwords, messages, or window content. Never transmit activity remotely or log individual events. Store aggregates only. Pause and stop must be available before native monitoring ships.

## Workflow and Definition of Done

Use the [worktree skill](.agents/skills/worktree/SKILL.md) to create, open, or remove linked worktrees.

Keep changes scoped to the [roadmap](docs/roadmap.md); update documentation and ADRs when contracts change. Bound memory, separate capture/aggregation/persistence, and avoid event-by-event SQLite writes. Document data-loss limits and platform limitations.

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release` for executable changes. Done means tested behavior, passing applicable gates, updated docs, and explicitly reported unavailable platform checks. PRs explain purpose, validation, and linked issues. Use [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/) with concise imperative subjects: `<type>[optional scope]: <description>`. Release notes are built from `feat`, `fix`, and `perf` commits.

Before any commit or push, check the computer's current local date and time. From 09:00 inclusive to 18:00 exclusive, do not commit or push unless the user explicitly requested that action. Complete other authorized work, leave changes for review, and tell the user that committing or pushing must wait until outside that window.
