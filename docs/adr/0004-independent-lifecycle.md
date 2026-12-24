# 0004: Independent collector lifecycle

Status: Accepted; background start and command-line controls implemented, autostart deferred.

## Context

Monitoring must continue with the GUI closed and be usable without Tauri. A system-wide privileged service is unnecessary.

## Decision

Use a per-user executable with explicit stopped/running/paused states and a user-scoped OS lock before capture. Define control transitions in application tests before implementation. Closing the GUI only disconnects its client. Stop disables capture, drains accepted events, flushes aggregates, and exits with an error if durability cannot be confirmed. Pause disables counting without silently buffering input for later.

Handle termination signals, suspend/resume, and time transitions with deterministic boundaries. Use monotonic flush deadlines and no busy polling. Plan OS-specific per-user autostart only after lifecycle behavior is tested; do not install anything during the foundation.

## Consequences

The collector owns storage and resources. Crashes can lose pending memory. SIGINT, SIGTERM, and SIGHUP stop; SIGUSR1 pauses; SIGUSR2 resumes. The lock is `$XDG_RUNTIME_DIR/keymeter.lock`, or beside the database without that variable. Pause keeps the X subscription and discards events. The monitor writes its PID and state into the lock file. The `stop`, `pause`, `resume`, and `status` commands trust it only while the lock is held, then signal that PID; `stop` fails unless the monitor recorded a confirmed final save. `start` runs `monitor` in its own process group and returns once capture is ready. This local control is not the IPC of ADR 0006.

Suspend/resume has no special handling or tests yet.
