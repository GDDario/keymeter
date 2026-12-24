# 0003: Native OS monitoring

Status: Accepted; Linux X11 implemented, Windows deferred.

## Context

Global activity collection differs by display server and OS. Accessibility or input access must not be bypassed.

## Decision

Prioritize XInput2 raw key, button, and motion events on Xubuntu X11; evaluate scroll valuators and duplicate master/slave events in a tested spike. Prefer a safe Rust X11 binding if it supports the required extension. Never translate keycodes into characters. Validate repeat and movement semantics before promising counts or physical distance.

On Windows evaluate supported `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks against Raw Input for metric fidelity and overhead. Hooks require a message loop; callbacks must return promptly and only normalize/enqueue. Keep all OS code conditionally compiled, isolate unavoidable unsafe code with safety invariants, and retain Linux builds.

Wayland has no assumed general-purpose global capture path. Detect an unsupported session and explain the limitation; do not use privileged evdev access as a bypass. Any future permissioned portal support needs a separate decision.

## Consequences

Dedicated capture threads, bounded queues, synthetic adapter contracts, and separate real-session tests are required. References: [XInput2 protocol](https://www.x.org/releases/current/doc/inputproto/XI2proto.txt), [Windows keyboard hooks](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc), and [mouse hooks](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelmouseproc).

## Linux capture semantics

The adapter uses `x11rb` (no unsafe code in this repository) and selects XI 2.1+ raw events for master devices only, so each physical event is seen once.

- Keypresses: each raw press, including modifiers. Auto-repeat is not counted. Keycodes are never read.
- Clicks: each press of any button except 4–7.
- Scroll steps: each press of buttons 4–7, including those the server emulates from smooth scrolling.
- Pointer distance: Euclidean length of unaccelerated X/Y deltas from relative devices, with fractions carried over. Absolute devices (touchscreens, tablets, some virtual machine pointers) are not measured.
- Injected input (XTEST, for example automation or remote desktop) is counted. Absolute XTEST pointer moves can inflate distance.

Losing the X connection flushes accepted events and exits with an error.
