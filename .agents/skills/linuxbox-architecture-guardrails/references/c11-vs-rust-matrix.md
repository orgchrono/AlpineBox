# Rust vs C11 vs Scripts

| Need | Choose | Why |
| :-- | :-- | :-- |
| Target daemons (IR, LED, Web Hub, updater) | Static-musl Rust | memory safety, tiny RSS (about 1 MiB each), one multi-call binary |
| Host CLI, TUI, OTA, image builder orchestration | Rust | cross-platform `pwsh` + `bash`, shared SSOT crates |
| Direct-ABI shim loaded by a foreign process (e.g. Widevine compat `.so`) | C11 | must match a C ABI; build with `-std=c11 -Wall -Wextra -Werror -Wpedantic` and ASan/UBSan on host tests |
| Tight real-time micro-helper with no dependencies | C11 (or Rust `no_std`) | only if Rust adds measurable cost |
| Kodi add-on entry points | Thin Python bridge (`< 150` LOC) | Kodi requires embedded Python; delegate to native binaries |
| One-shot boot glue (OpenRC scripts) | POSIX `sh`, checked with `bash -n` and `shellcheck` | keep logic minimal |

## ABI reminders (Linux/musl)
- `#[repr(C)]` structs get compile-time `size_of` asserts (e.g. `LircScancode` 24 B, GPIO handle request 364 B, `RawInputEvent` 16 B on 32-bit ARM vs 24 B on 64-bit).
- Cast `ioctl` request codes with `as _` (musl takes `c_int`, glibc `c_ulong`).
- Never use `libc::input_event` on 32-bit ARM musl 1.2+ (userspace `time_t` is 64-bit, the kernel event is not).
