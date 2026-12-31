# Development conventions

## Rust and dependencies

Use stable Rust, edition 2024. The workspace declares the edition's minimum Rust version (1.85); actual minimum-version compatibility must be tested before claiming support for every dependency on that compiler. Keep the application lockfile and use `--locked` in reproducible builds. SQLite's bundled build needs a C toolchain. Do not install frontend dependencies in Phase 1.

Use rustfmt defaults (four spaces), snake_case modules/functions, PascalCase types, and SCREAMING_SNAKE_CASE constants. Prefer private fields and validated constructors. Propagate recoverable failures with `Result`; give errors context at boundaries without event payloads. Production `unwrap` and `expect` are denied by workspace Clippy rules; test-only allowances are scoped to tests. Unsafe code is denied by default: any future native module allowance requires narrow scope, documented safety invariants, and an ADR/review. The Windows platform module has this allowance, recorded in [ADR 0003](adr/0003-native-monitoring.md#windows-capture-semantics).

Keep dependencies few and module boundaries explicit. No async runtime is needed for the foundation. Do not add comments explaining ordinary code. Preserve existing comments and document necessary unsafe invariants.

## Changes and review

Follow the authoritative [agent guide](../AGENTS.md), [TDD workflow](testing.md), and [roadmap](roadmap.md). Tests must demonstrate behavior before its implementation. Record Red and Green commands/results in review notes. Run the quality gates in the README, update contracts/documentation with changes, and report unavailable OS checks honestly.

Use concise imperative commit subjects; this workspace has no readable Git history to establish a stronger convention. PRs state the problem, resulting behavior, tests, limitations, and related issues. Include screenshots for UI work in Phase 2. The commit/push time restriction is defined in root AGENTS.md.

## Privacy

Normalize input to counts or movement/scroll quantities at the platform boundary; discard keycodes and other native identifiers immediately. Never retain text, ordered key identities, clipboard, screenshots, credentials, or window contents. No remote activity transmission. Diagnostics may include aggregate health counters and errors, never individual input events. Do not derive Debug for native payloads or enable SQL parameter/event tracing.
