# 0005: Tauri 2 desktop in Phase 2

Status: Accepted direction; all implementation deferred.

## Context

Linux and Windows need a lightweight interface without coupling collector lifetime to a webview.

## Decision

Use Tauri 2, React, strict TypeScript, and Vite in `apps/desktop` when Phase 2 is authorized. Tauri commands or a narrowly scoped plugin connect to collector IPC. No direct SQLite or duplicate aggregation logic. Use Vitest and React Testing Library with TDD; design accessibility, themes, tray, charts, controls, and export deliberately.

## Consequences

No frontend manifests, dependencies, or Tauri scaffolding in Phase 1. UI and collector can evolve independently behind versioned contracts.
