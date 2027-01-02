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

Use descriptive snake_case test names, such as `failed_flush_keeps_pending_counts_for_retry`. There is no arbitrary percentage coverage gate; cover supported rules, failure boundaries, and regressions. The X11 end-to-end tests are opt-in because they inject input. With `Xvfb`, `xdotool` and `xinput` installed, run:

```sh
cargo test -p keymeter-collector --test x11 -- --ignored
```

Each test starts its own isolated Xvfb with TCP disabled and terminates it when the test ends; tests may run concurrently. A test runner killed with SIGKILL leaves its servers running. Never direct X11 test input at a desktop display. The adapter queue test exercises overflow with capacity one; the monitor unit test separately verifies its aggregate report. Xvfb and XTEST do not establish physical device behavior, absolute-device exclusion, or smooth-scroll valuator behavior. Real desktop and distribution validation remains necessary. The held-key and two-master tests show that one hold counts once while server auto-repeat is active and that XTEST input on each master pair, including a pair created after capture starts, counts once; server auto-repeat produces no XI2 raw events on Xvfb, so they do not exercise the raw repeat flag, the relative-device cache reset on hierarchy changes, or physical multi-device hardware.

The monitor recovery test injects one repository failure, retries through the periodic monitor path, and reopens a temporary SQLite database. Fixed timestamps exercise UTC boundaries and out-of-order input. Other tests hold a real SQLite write lock to block a periodic flush, save events on both sides of UTC midnight, and set `TZ` on child processes only. The opt-in Xvfb tests also SIGSTOP and SIGCONT the monitor and server, SIGKILL the monitor after a periodic flush and start it again, and block the final save during `stop`. A simulated time gap or stopped process does not emulate physical suspend, an X server reconnect, or OS scheduling; these remain separate platform validation work. The Xvfb lifecycle test exercises control commands, restart persistence, and single instance with isolated runtime and database directories. Lock tests cover distinct database names, an occupied lock without a verifiable owner, and a legacy publication interrupted while shortening a record.

### Windows

The native Windows tests are also opt-in. Windows has no equivalent of Xvfb, so they inject input into the current desktop:

```sh
cargo test -p keymeter-collector --test windows -- --ignored
```

They press only F23 and F24, click inside a window of their own, and undo each pointer movement and scroll step. They run one at a time with temporary databases and a private `LOCALAPPDATA`. Leave the keyboard and mouse alone for about 30 seconds: physical input is counted too and makes the totals differ. CI runs them on an isolated runner.

They cover all four metrics, held keys, absolute moves, queue overflow, the command-line controls, a killed monitor, a blocked final save, both locks, Ctrl+Break, and the end-of-session messages. Injected input does not establish the behavior of physical devices, and a sent end-of-session message is not a real sign-out or shutdown.

For guided physical input checks, build the release executable and run `pwsh -File scripts/validate-windows.ps1` at the computer with other KeyMeter processes stopped. Use `-Only` to select scenarios, or `-PrepareSessionEnd` before signing out or restarting and `-VerifySessionEnd` after signing back in. The script uses temporary databases and reports measured results; it does not validate devices or scenarios that were skipped, and the session-end check does not verify individual counts.

The ten native tests passed on 2027-01-01 on Windows 11 Home Single Language build 26300. One of them compares known keypresses, clicks, scroll steps, and pointer movement with all four totals in `keymeter stats`. The guided physical checks have not been run yet.

Validated on 2026-12-31 on Windows 11 Home Single Language build 26300 with rustc 1.101.0, MSVC 14.35, and Windows SDK 10.0.22000. A release monitor left idle for 45 seconds used no measurable CPU time, with a 9.6 MiB working set, 1.5 MiB of private memory, and 5 threads.

## Commands

Run `cargo test --workspace`; focus with `cargo test -p keymeter-collector <test_name>` or `cargo test -p keymeter-collector --test sqlite`. Formatting, Clippy, and release commands are listed in [README](../README.md). Linux results do not establish Windows build or native behavior correctness, and the reverse is also true.

The [GitHub Actions workflow](../.github/workflows/tests.yml) runs formatting, Clippy, tests, and a release build on Linux for every pull request and push to `main`. The same workflow runs Clippy, tests, the native Windows tests, and a release build on Windows. Native X11 integration remains opt-in.

The [Packages workflow](../.github/workflows/packages.yml) checks release builds and native tests on Windows and musl Linux, verifies static linking, and generates dependency notices for packaging changes and release tags.

The Windows installer job runs on a disposable runner using its real per-user paths. It tests installation, capture, upgrade and removal, including blocked final saves and preserved statistics. Manual Windows 11 installer validation remains necessary.

The Linux package workflow tests deb on Debian and Ubuntu, rpm on Fedora, and AppImage on all three in disposable containers. It uses Xvfb and synthetic input to check lifecycle totals, upgrades, removal, and retained statistics; AppImage tests also check its mount and extraction behavior. These checks do not replace validation in a real X11 desktop session.

## Resource measurements

With `Xvfb`, Cargo, Python 3, `libX11` and `libXtst` installed, run:

```sh
scripts/measure-collector
```

The script builds the release collector and runs four scenarios at the same time for about 40 seconds. Each scenario has its own Xvfb with TCP disabled, temporary runtime directory, database and `monitor` process. It injects XTEST input only into those servers and prints counts only. After a 3 s warm-up, CPU time and voluntary context switches are summed over all threads for a 30 s window. Totals are read after `keymeter stop`. The script exits with status 1 when key, click, scroll or motion counts differ from the injected ones by anything other than the reported dropped and rejected events.

The steady mix is 60% relative motion, 20% keys, 10% clicks and 10% scroll steps, paced one event at a time. A key or button event is one press and release. The burst scenario sends the same mix as fast as the Python generator and Xvfb accept it, so its rate is not the collector's maximum.

Measured on 2026-12-29. Each value is the median of three runs, followed by minimum and maximum when they matter.

| Measure | Idle | Paused, no input | Steady | Burst |
| --- | --- | --- | --- | --- |
| Injected events/s | 0 | 0 | 1000 | 216,315 (168,605–216,918) |
| CPU, % of one core | 0.025 (0.025–0.028) | 0.025 (0.024–0.028) | 3.30 (3.27–4.15) | 174 (155–174) |
| Voluntary context switches/s | 10.0 | 10.0 | 2000 (1996–2039) | 3982 (3948–6540) |
| RSS at window start, KiB | 5236 | 5216 | 5288 | 5392 (5328–5584) |
| RSS at window end and peak (`VmHWM`), KiB | 5236 | 5216 | 5360 (5316–5400) | 5524 (5456–5628) |
| PSS at window end, KiB | 1105 | 1103 | 1160 | 1306 (1299–1406) |
| Threads | 2 | 2 | 2 | 2 |
| Database + WAL before stop, bytes | 12,288 + 0 | 12,288 + 0 | 12,288 + 32,992 | 12,288 + 32,992 |
| Database after stop, bytes | 12,288 | 12,288 | 12,288 | 12,288 |
| Dropped / rejected events | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |

Counted totals matched injected totals in every run: about 33,000 events per steady run and 5.7 to 7.1 million per burst run.

Environment: AMD Ryzen 7 5800H (16 threads), Linux 7.0.0-56-generic, Xvfb 2:21.1.22-1ubuntu1.3, rustc 1.99.1, Cargo release profile. The machine was not dedicated: an Android emulator and desktop applications stayed open. The 1-minute load average was about 3.5 before each run and 4.3, 4.3 and 5.7 after it. Flutter tests from another project overlapped the third run, which gives the highest steady CPU and the lowest burst rate. The 5- and 15-minute averages were still 9 to 13 from earlier work.

One later run at a load average of 9 to 12 gave 5.1% CPU in the steady scenario and exact counts.

A trial run of an earlier version of the script, with a load average of 15 to 20, reported 2383 dropped events out of about 4.9 million in the burst scenario. The missing counts added up to the reported drops. The 4096-event queue can therefore overflow on a busy machine. It can also overflow while a flush waits up to the 2 s SQLite busy timeout on a locked database.

Limits: Xvfb is a virtual server and XTEST input is synthetic, so these numbers do not describe a real desktop session, physical devices, their event rates or smooth scrolling. The paused scenario receives no input, so it does not measure the cost of discarding events while paused. A 30 s window does not show long-term memory or database growth, and CPU time is not power use. Xvfb and generator CPU are not included.
