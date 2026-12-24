# 0002: SQLite aggregate storage

Status: Accepted; daily synthetic slice implemented first.

## Context

Offline statistics need transactional local persistence with no database service and no raw activity history.

## Decision

Only the collector owns SQLite through an application repository port. Use bundled SQLite, parameterized statements, an explicit transaction for each aggregate batch, and ordered transactional migrations tracked by `user_version`. Reject future schema versions. Store daily UTC totals initially; the date primary key supplies the lookup index. No raw event table.

Use the platform's per-user data directory, WAL, `synchronous=FULL`, and a bounded busy timeout. Application memory holds deltas until a successful flush; SQL adds them to existing totals with checked integer constraints. Reopening must preserve committed totals. Do not retry a known committed batch. Hourly/history queries and schema additions belong to later migrations.

## Consequences

No external service, with explicit crash boundaries and a bundled C build dependency. Keep database, WAL, and SHM files private; copy/export through a consistent SQLite backup in future tooling. WAL is not encryption and should stay on a local filesystem. See SQLite's [WAL documentation](https://www.sqlite.org/wal.html) and [PRAGMA reference](https://www.sqlite.org/pragma.html).
