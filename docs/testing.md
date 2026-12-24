# Testing

## Mandatory Red–Green–Refactor

1. Specify one behavior in a failing test.
2. Run it and inspect the failure. Missing APIs may establish the initial Red; runtime assertions must fail for the intended reason when APIs exist.
3. Implement only what makes that behavior pass.
4. Run the focused suite, then refactor with tests green.
5. Run all relevant tests and the quality gates before delivery.

Production behavior must never precede its test. Add bug regression tests first. Keep Red/Green evidence in the change notes. Do not introduce tests that merely duplicate implementation details.

## Boundaries

- Domain unit tests live beside the module in `#[cfg(test)]` sections. Cover count invariants and arithmetic boundaries.
- Application tests use a small in-memory repository to assert observable totals, explicit flush boundaries, bounded capacity, and recovery after failure. Supply timestamps directly; never sleep or read the real clock.
- SQLite integration tests in `apps/collector/tests/` use real temporary file databases. Cover restart durability, migrations, unknown schemas, additive writes, rollback, and absent days. No shared user database or global environment mutation.
- CLI integration tests invoke Cargo's compiled executable with temporary paths and explicit instants. Include invalid arguments and storage failure behavior.
- Future shared platform contract tests feed deterministic normalized fixtures through each adapter. Native OS tests must be separately marked/opt-in and run on Linux X11 or Windows with an appropriate session. No physical input for ordinary tests; do not pretend synthetic fixtures validate actual OS capture. For any Wayland path approved by a future ADR, run opt-in native tests in real sessions for each supported compositor and validate its documented metrics and limitations.
- Phase 2 will use Vitest and React Testing Library, plus desktop IPC integration tests.

Use descriptive snake_case test names, such as `failed_flush_keeps_pending_counts_for_retry`. There is no arbitrary percentage coverage gate; cover supported rules, failure boundaries, and regressions. The X11 end-to-end test is opt-in because it injects input: start an isolated server (`Xvfb :97`), then run `KEYMETER_TEST_DISPLAY=:97 cargo test -p keymeter-collector --test x11 -- --ignored` (needs `xdotool`). Never point it at your desktop display.

## Commands

Run `cargo test --workspace`; focus with `cargo test -p keymeter-collector <test_name>` or `cargo test -p keymeter-collector --test sqlite`. Formatting, Clippy, and release commands are listed in [README](../README.md). Linux results do not establish Windows build or native behavior correctness. Windows CI and Xubuntu X11 integration are required before those adapters ship.

The [GitHub Actions workflow](../.github/workflows/tests.yml) runs formatting, Clippy, tests, and a release build on Linux for every pull request and push to `main`. The same workflow runs Clippy and tests on Windows. Native X11 integration remains opt-in.
