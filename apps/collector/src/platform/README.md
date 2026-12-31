# Platform adapters

`linux/` holds the XInput2 capture adapter, `windows/` the Raw Input adapter. Each also holds its input normalization and the locking and control calls behind `infrastructure/instance.rs`. Unsafe code is allowed only in `windows/`, with a safety invariant on each block. Keep shared domain/application code independent of OS APIs. See [native monitoring ADR](../../../../docs/adr/0003-native-monitoring.md) and [testing strategy](../../../../docs/testing.md).
