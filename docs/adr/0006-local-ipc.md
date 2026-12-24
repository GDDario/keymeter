# 0006: Versioned local IPC

Status: Accepted design direction; implementation deferred to milestone 6.

## Context

A future GUI needs controls and aggregate queries without a network service or database access.

## Decision

Use Unix domain sockets on Linux and named pipes on Windows. Define a platform-independent, versioned request/response contract with request IDs, bounded framing, size limits, explicit method names, and structured error codes. Choose serialization during the IPC milestone. Support status, start/pause/resume/stop, and aggregate queries; no native event stream.

Use an owner-only runtime directory/socket on Linux, validate peer UID, and reject unsafe existing socket paths. On Windows apply an explicit current-user ACL, reject remote pipe clients, and validate client identity. Same-user access is the trust boundary; local IPC alone does not authenticate arbitrary processes as the GUI. Validate all requests.

The collector owns endpoint creation and cleanup after acquiring its instance lock. Negotiate protocol compatibility; reconnect with bounded backoff and re-query status. Correlate replies, reject incompatible versions, and distinguish timeout/disconnection from confirmed control completion. Never blindly replay non-idempotent operations after an ambiguous disconnect.

## Consequences

No public TCP, HTTP server, remote activity transmission, or GUI SQLite connection. Test permissions, malformed/oversized messages, incompatible versions, concurrent clients, stale endpoints, and reconnection before shipping.
