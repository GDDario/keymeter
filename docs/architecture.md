# Architecture

## Scope and dependency direction

Phase 1 is a per-user Rust collector, independent of any GUI. One package exposes a library for tests and a binary composition root. There is Linux X11 and Windows monitoring in a per-user process with command-line controls; there is no autostart, IPC server, or frontend.

```text
main (composition)
  ├─ infrastructure → application ports → domain
  └─ platform (Linux X11, Windows) → normalized domain events
```

`domain/` owns metrics and invariants. `application/` accepts normalized events, aggregates them, and defines the statistics repository port. `infrastructure/` owns SQLite, migrations, storage paths, and later scheduling/configuration/logging/IPC. `platform/` owns conditionally compiled native implementations. Only the composition root selects concrete adapters. General-purpose date types are allowed in domain; OS, SQLite, and UI dependencies are not.

## Foundation slice

Synthetic `KeyPress` carries only an injected UTC instant, with no key identity or typed content. Daily statistics use UTC calendar days and nonnegative counts bounded by SQLite's signed 64-bit integer range. The application groups pending deltas by day, with a maximum of 32 pending days. A new day beyond capacity is explicitly rejected; existing days can still accumulate. No raw event is retained.

`record` never touches storage. Explicit `flush` adds all deltas in one transaction and clears them only after success. Empty flushes do nothing. The repository port requires atomic all-or-nothing batches; callers must not replay successfully acknowledged batches. Retrieval returns committed totals or absence, not pending deltas. The `synthetic-keypress` command is a finite demonstration that flushes before returning.

## Time and future metrics

Initial daily buckets are explicitly UTC, independent of host timezone or wall-clock changes. Clicks, scroll steps, and pointer distance share the daily buckets. Hourly and local-calendar reporting are not implemented. Before local reporting ships, persist bucket UTC start plus captured timezone/offset metadata; distinguish repeated DST hours by UTC start. Do not reinterpret old buckets after a timezone change. Inject wall-clock timestamps; use monotonic deadlines for scheduling, never invent activity for gaps. The adapters integrate relative deltas rather than positions; they have no suspend notification or explicit reset. Test midnight, DST, clock rollback, and timezone changes before enabling those behaviors.

Mouse distance is in device units, never physical distance without calibration. Capture semantics are defined in [ADR 0003](adr/0003-native-monitoring.md).

## Persistence and failure boundaries

Use bundled SQLite in a user-specific application data directory, WAL with `synchronous=FULL`, a finite busy timeout, versioned `user_version` migrations, and transactional additive upserts. The daily primary key indexes date lookup; add hourly/history indexes only with their queries. Reject unknown newer schemas. SQLite integer overflow must fail and roll back the whole batch. SQLite is not encrypted: local OS permissions protect access; backups and exports require equal care.

Unflushed memory is lost on abnormal termination. The monitor flushes every 5 seconds (not yet configurable) and queues at most 4096 events; it reports dropped event counts without payloads, discard newest on overflow, and retain bounded aggregate state on database failure. If it fills, report degraded monitoring rather than silently discarding data. Events rejected by the pending-day or count limits are reported as a cumulative count at the flush cadence and at the end, never one line per event. Loss can exceed the flush interval during database failure; never claim exact crash recovery. Close the event queue to new offers, drain accepted events, flush, and acknowledge shutdown only after success. An offer that cannot immediately acquire the queue gate contends with that close, so it is refused without being counted: it falls after the stop boundary, and capture never waits on the gate. "Accepted" means read from the X connection or the Windows message queue: if the monitor process is stalled, input typed before a stop can be lost and input typed during a pause can be counted after resume. A crash after commit but before acknowledgment is an uncertain outcome; do not blindly retry it across restarts. Add batch IDs only if replay becomes a requirement.

## Native capture, lifecycle, and IPC

See [native monitoring ADR](adr/0003-native-monitoring.md), [lifecycle ADR](adr/0004-independent-lifecycle.md), and [IPC ADR](adr/0006-local-ipc.md). Native callbacks only normalize and enqueue; aggregation/storage run separately. No network listener or privileged system service is justified. The monitor acquires a per-user control lock and a database lock before capture; its states are stopped, running, and paused, controlled by signals on Linux and named events on Windows ([ADR 0004](adr/0004-independent-lifecycle.md)). GUI closure is independent of those states.
