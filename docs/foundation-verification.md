# Foundation verification

## TDD evidence

The following cycles were executed during foundation development:

| Boundary | Red command | Observed failure | Green |
| --- | --- | --- | --- |
| Domain | `cargo test --offline -p keymeter-collector --lib` | Missing `DailyStatistics` and `CountOverflow` | 2 tests passed after implementation |
| Application | `cargo test --offline -p keymeter-collector --lib application` | Missing normalized event, collector, and repository port | All 6 library tests passed after implementation |
| SQLite | `cargo test --offline -p keymeter-collector --test sqlite` | Missing infrastructure adapter | 7 integration tests passed after implementation |
| Executable | `cargo test --offline -p keymeter-collector --test cli` | All 6 behavior assertions failed against the empty executable | 6 integration tests passed after implementation |

An initial dependency-resolution failure was an environment problem, not Red evidence. Network resolution was unavailable. Disabling unused rusqlite defaults removed an uncached optional dependency; all required dependencies were available locally. SQLite's `fallible_uint` feature enables checked unsigned integer conversion.

## Scope of evidence

Tests exercise injected timestamps, in-memory application boundaries, real temporary SQLite files, and compiled subprocesses. They never request native input access or physical keyboard/mouse activity. No Windows target or native display-session validation is claimed.

## Quality gates

Executed successfully on Linux x86_64 with stable Rust 1.98.1 / Cargo 1.98.1:

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed |
| `cargo test --workspace` | Passed: 6 library + 7 SQLite + 6 CLI tests |
| `cargo build --release` | Passed |

All local Markdown links were checked and resolved. Only `x86_64-unknown-linux-gnu` is installed. Windows compilation, Windows ACLs/native APIs, and real Xubuntu X11 capture remain unverified; no native adapters exist yet. Minimum-version Rust 1.85 compilation was not performed. The workspace's `.git` placeholder is not a readable Git repository; no commits or pushes were performed.
