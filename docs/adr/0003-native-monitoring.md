# 0003: Native OS monitoring

Status: Accepted; Linux X11 and Windows implemented.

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

## Windows capture semantics

The adapter uses Raw Input, registered for keyboards and mice with `RIDEV_INPUTSINK`. Microsoft [recommends it over low-level hooks](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc) for monitoring. Raw Input receives copies, so a slow monitor cannot delay the user's input, and Windows does not silently remove it after a timeout as it does with hooks. It also reports [relative motion that ignores the pointer speed setting](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawmouse), like the unaccelerated deltas used on X11.

- Keypresses: each key press, including modifiers. Raw Input does not mark auto-repeat, so a press equal to the last one on the same keyboard, with no release in between, is a repeat and is not counted. For this the adapter holds one scan code per keyboard in memory, for at most 16 keyboards, until that key is released or another is pressed. It is never logged, stored, or translated. The virtual key is only compared with `0xFF`, which marks codes without a key of their own, such as the extra ones sent for Print Screen and Pause.
- Clicks: each press of any of the five mouse buttons.
- Scroll steps: each accumulated `WHEEL_DELTA` (120) on the vertical or horizontal wheel. High-resolution movement adds up, and movement in the opposite direction subtracts from an incomplete step.
- Pointer distance: Euclidean length of relative X/Y deltas, with fractions carried over. Absolute devices (tablets, touchscreens, Remote Desktop, and some virtual machine pointers) are not measured.
- Injected input (`SendInput`, for example automation) is counted.
- A report that cannot be read counts as one dropped event.

A key released while Windows withholds input, such as on the lock screen, can hide the next press of that same key if no other key comes first.

Permissions review: the monitor needs no elevation, service, driver, or installer, and asks for no user consent, because Windows does not gate Raw Input for desktop applications. It sees only the session it runs in. Windows may withhold input typed into elevated windows from an unelevated monitor; this is not validated. The database, log, and lock files inherit the permissions of their directory.

Unsafe code is limited to `platform/windows/`, which calls the Win32 API through `windows-sys`. Each block states its safety invariant, and handles are owned by `OwnedHandle` where Windows allows closing them.
