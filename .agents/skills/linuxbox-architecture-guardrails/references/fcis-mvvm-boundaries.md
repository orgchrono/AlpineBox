# FCIS and MVVM/MVU Boundaries in LinuxBox

## FCIS split for target daemons
| Layer | Contents | Allowed | Forbidden |
| :-- | :-- | :-- | :-- |
| Core (pure) | keymap parsing, action resolution, debounce/tap state machines, LED drive math (gamma 2.0), HTTP request parsing, telemetry formatting | data in/data out, `serde`, `std::collections` | `std::fs`, `std::net`, `std::process`, `libc`, clocks (inject `Instant`) |
| Shell (imperative) | `/dev/gpiochip*`, `/dev/lirc*`, `/dev/input/event*`, `/dev/uinput`, sockets, `spawn`, signal handlers, atomic file writes | thin adapters, `unsafe` only at FFI with `// SAFETY:` | business decisions |

Suggested target-runtime module layout (each file `<= 350` LOC):
- `ir/`: `keymap.rs`, `actions.rs`, `state.rs` (pure) + `lirc.rs`, `input_dev.rs`, `uinput.rs`, `saradc.rs` (shell)
- `led/`: `config.rs`, `effects.rs`, `drive.rs`, `net_health.rs` (pure) + `gpio.rs`, `pwm.rs`, `sysfs.rs` (shell)
- `web/`: `http.rs`, `routes.rs`, `telemetry.rs`, `csrf.rs` (pure) + `server.rs`, `worker_proxy.rs` (shell)

## MVVM/MVU for UI crates
- **View**: renders a state snapshot (Ratatui widgets, HTML templates); no I/O.
- **ViewModel / reducer**: `fn update(state, msg) -> (state, effects)` is pure and unit-testable.
- **Service**: executes effects (SSH, OTA, camera fetch) and feeds results back as messages.

## Review checklist
- Does any pure module import I/O? Fail.
- Does a view call SSH/subprocess/filesystem? Fail.
- Is a constant, path, or string duplicated outside the SSOT? Fail.
- Is a file over 400 LOC without a ratchet entry? Fail.
