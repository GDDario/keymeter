# 0004: Independent collector lifecycle

Status: Accepted; background start and command-line controls implemented, autostart deferred.

## Context

Monitoring must continue with the GUI closed and be usable without Tauri. A system-wide privileged service is unnecessary.

## Decision

Use a per-user executable with explicit stopped/running/paused states and a user-scoped OS lock before capture. Define control transitions in application tests before implementation. Closing the GUI only disconnects its client. Stop disables capture, drains accepted events, flushes aggregates, and exits with an error if durability cannot be confirmed. Pause disables counting without silently buffering input for later.

Handle termination signals, suspend/resume, and time transitions with deterministic boundaries. Use monotonic flush deadlines and no busy polling. Plan OS-specific per-user autostart only after lifecycle behavior is tested; do not install anything during the foundation.

## Windows

Windows follows the same contract with its own mechanisms:

- **Control:** the monitor creates three events named `Local\keymeter-<pid>-stop`, `-pause`, and `-resume`. The commands set them in place of signals. Default security limits them to the same user, and `Local` to the same sign-in session. If pause and resume are both pending, resume wins.
- **Locks:** the control lock is `%LOCALAPPDATA%\keymeter\keymeter.lock`, and the database lock keeps the Linux rules. Windows locks block reads, so the locked byte sits far past the record. Windows does not tell which process holds a file, so the recorded process only has to be running; a control request still reaches only a process that created the events for its own PID.
- **End of the session:** Ctrl+C, Ctrl+Break, and closing the console stop the monitor. A hidden window receives the sign-out and shutdown notice, because Windows does not send those console events to a process that uses windows. In both cases the handler waits while the monitor saves, since Windows may end the process when it returns. Windows also limits that wait, so a blocked database can still lose pending counts.
- **Background:** `start` runs `monitor` without a console and without inheriting the caller's standard handles, so a script that captures the output of `start` does not wait for the monitor to exit.
- **Session:** `monitor` and `start` refuse to run without an interactive desktop.

## Consequences

The collector owns storage and resources. Crashes can lose pending memory. SIGINT, SIGTERM, and SIGHUP stop; SIGUSR1 pauses; SIGUSR2 resumes, and the latest pause or resume request wins. Signals pending at the same time, as for a stalled monitor, are delivered in an order chosen by the kernel, so send order is then not preserved. `monitor` holds two locks before capture: the per-user control lock, `$XDG_RUNTIME_DIR/keymeter.lock`, and a database lock beside the resolved database, with `.lock` appended to the complete database name (for example, `statistics.sqlite3.lock`). Without that variable, or when both name the same file, the database lock is also the control lock. The database lock stops monitors in different environments from counting the same input twice into one database. A database that resolves to one of its own lock files is refused. This replaces the earlier extension-replacing sidecar name; monitors using different versions must not run concurrently for the same database. Without `XDG_RUNTIME_DIR`, controls use the new sidecar, so an older monitor must be stopped using its original version before upgrading. A lock path holding foreign content is refused and left untouched. Pause keeps the X subscription and discards events. The monitor writes its PID and state into both lock files. The `stop`, `pause`, `resume`, and `status` commands trust the control lock file only while it is locked and the recorded process has it open, then signal that PID; an occupied lock without a verifiable state is an error, not a stopped monitor. `stop` fails unless that PID recorded a confirmed final save; pause and resume confirm the state of the signaled PID. `start` runs `monitor` in its own process group and returns once capture is ready. This local control is not the IPC of ADR 0006.

A deterministic gap between timestamped events exercises aggregation and persistence without generating activity during the gap. An opt-in Xvfb test also stops the monitor and server with SIGSTOP and resumes them. Neither is a physical suspend test: there is no OS suspend notification, and X server behavior, queued input, and scheduling across actual suspend remain unvalidated. The queue closes to new offers before final draining; an offer contending with this boundary is refused without being counted, as it falls after the stop boundary.
