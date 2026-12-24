# 0001: Pragmatic hexagonal architecture

Status: Accepted.

## Context

Privacy rules and aggregation must be testable without SQLite, input devices, or a GUI. Splitting every layer into a crate adds overhead before reuse exists.

## Decision

Use domain, application, infrastructure, and platform modules in one collector package. Application defines repository ports and depends on domain; adapters depend inward. The executable composes adapters. Use a library target for focused integration tests, not a separate library crate. Extract crates only for demonstrated sharing.

## Consequences

Fast deterministic tests and replaceable adapters, with module dependency direction enforced by review. Rust does not enforce this layering within one crate; do not infer it from directory names alone.
