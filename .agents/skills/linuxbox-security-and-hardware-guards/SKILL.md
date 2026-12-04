---
name: linuxbox-security-and-hardware-guards
description: >-
  Enforces LinuxBox physical-hardware safety (protected GPIOs, RK322x critical bus pins, Hi-Z latch
  rule, U-Boot FIT/eMMC backup and size bounds), Web Hub and OTA security (CSRF, loopback worker,
  checksums/signatures), and non-destructive streaming-token persistence. Use before touching GPIO,
  LED, eMMC, U-Boot, OTA, Web Hub, or account storage code.
---

# LinuxBox Security and Hardware Guards

## Hardware (never violate)
1. Never drive `[[protected_gpios]]`, `RK322X_CRITICAL_BUS_PINS` (SDMMC `1:16..21`, eMMC `1:22..31` + `2:7`, UART2 `1:10..11`), `gpiochip2:0..6`, or any pin whose `mux_owner != (MUX UNCLAIMED)`. Apply the RK322x list only when the board SoC is RK322x; other SoCs use their own `[[protected_gpios]]`.
2. Hi-Z latch: closing a gpiochip does not restore input mode. Always go `low -> high -> hiz` (or `hiz_others=true`) before releasing a pin.
3. Before any U-Boot FIT write: back up the first 4 MiB of `/dev/mmcblk2` on the box and locally; require FIT header `== 1536` bytes and `fdt-1` `<= 65536` bytes. Disable `ethernet@30200000` only inside U-Boot `fdt-1`, never in the Linux DTB.
4. Destructive maskrom/`dd` paths stay behind `allow_destructive_maskrom` (fail closed).
5. The IR daemon calls `led-ctl --shutdown` (not `--standby`) right before `/sbin/poweroff`.
6. Never force the `performance` governor unconditionally on Mali-400.

## Software security
1. Web Hub: constant-time CSRF check on every state-changing POST (token file `0600`), request size caps, allowlisted actions/profiles, loopback-only Python worker with idle timeout, no shell string interpolation of user input.
2. IPC: Kodi action files live under `/tmp/linuxbox-kodi-ipc/` owned by the desktop user; never reintroduce `/tmp/linuxbox-kodi-action.json`.
3. SSH/askpass: clear `LINUXBOX_ASKPASS_*` / `BTV_ASKPASS_*` after use; never pipe passwords into `--gpio-rpc` stdin (validate `sudo` before `exec`).
4. OTA/releases: verify SHA-256 (and signature when available) before extracting; replace running binaries by unlinking first (`ETXTBSY`); keep pre-OTA snapshot and automatic rollback.
5. Pin CI actions by commit SHA, use least-privilege `permissions`, and keep upstream downloads checksummed in `sources.toml`.

## Never wipe user logins
Disney+/Paramount+ (`script.module.slyguy/settings.db` `userdata_*`), Netflix (`nf_*.sqlite3`, `NFAuthenticationKey.key`), YouTube (`access_manager.json`, `api_keys.json`) must survive OTA, init, and deploy.

## Verify
```sh
cargo test --workspace
cargo run -p linuxbox-cli -- test --suite leds --host <BOX_IP>
cargo run -p linuxbox-cli -- test --suite services --host <BOX_IP>
```
`protected_gpios_untouched`, `web_hub_csrf`, and `electrical_readback` must PASS.
