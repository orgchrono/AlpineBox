# Changelog

All notable changes to **LinuxBox** (<https://github.com/orgchrono/LinuxBox>) are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [0.2.0] - 2026-12-03

### Fixed
- **Remote Mouse button froze a cursor in Kodi**: the BTV E9 NEC scancodes `0x404046`/`0x404047` (and the generic Android remote `0x00ff4d`) no longer map to `BTN_MOUSE` (`BTN_LEFT`) in the kernel RC keymap, which made Kodi's libinput treat the IR receiver as a pointer. They now emit `KEY_F6` (`mode:pcbox` in LinuxTV, `pcbox:toggle_mouse` in PCBox). `remote_keymaps_never_emit_pointer_buttons` guards against regressions.

### Added
- **Multi-ARM Intra-Box Hardware Detection & Developer Mode**:
  - New [`hw-probe`](assets/usr-local-bin/hw-probe) utility classifying Rockchip (`RK322x`, `RK3318`/`RK3328`, `RK3399`, `RK356x`, `RK3588`), Allwinner (`H3`/`H5`/`H6`/`H616`/`H618`/`H313`), Amlogic (`S905*`/`S912`/`S922X`), and Broadcom BCM platforms, collecting DT compatible/model strings, MAC OUIs, SDIO Wi-Fi VID:PIDs, `/dev/lirc*`, GPU/VPU nodes, and `[[protected_gpios]]`.
  - New ARM64 starter BoardSpec profiles: [`boards/rk3318-box.toml`](boards/rk3318-box.toml), [`boards/h616-tvbox.toml`](boards/h616-tvbox.toml), and [`boards/amlogic-s905x3.toml`](boards/amlogic-s905x3.toml), with generalized multi-ARM GPIO bounds in `linuxbox-schema` (`validate_gpio_pin`).
  - CLI `linuxbox board match --host <IP>` (scoring SoC, architecture, RAM, DTB hints, MAC OUI, `wifi.chip`, and storage) and `linuxbox dev {status,enable,disable,export-remote}`.
  - Web Hub Developer dashboard (`/dev`, `/api/dev`, `/api/dev/board.toml`, `/api/dev/remote.toml`, `/api/dev/logs?source=kodi|dmesg|ir`) featuring cached telemetry (`?refresh=1` opt-in), a 2s Live IR Monitor toggle, and secret-redacted diagnostic logs.
- **Kodi-Embedded Dynamic Deterministic 1-to-1 IR Mapper**:
  - Native Quick Menu (`DialogButtonMenu.xml`) entries `$LOCALIZE[32097]` (*IR Remote Mapping*) and `$LOCALIZE[32098]` (*Developer Mode*) backed by `service.linuxbox.accounts` (`run_remote_mapper` and `run_dev_mode`) in `en_gb`, `pt_br`, and `es_es`.
  - Deterministic 1-to-1 button capture and hot-reload overrides (`/etc/linuxbox/ir-overrides.json`, `/run/linuxbox-ir-learning.lock`) in [`ir-mouse-daemon`](assets/usr-local-bin/ir-mouse-daemon) with protected navigation key blocking (`KEY_UP`/`DOWN`/`LEFT`/`RIGHT`/`ENTER`/`OK`/`BACK`/`BACKSPACE`/`ESC`) and extended scancode display priority.
- **Zero-Hardcode SSOT Foundations & Native i18n**:
  - New [`crates/linuxbox-i18n`](crates/linuxbox-i18n/) crate + [`i18n/{en-US,pt-BR,es-ES}.toml`](i18n/) + [`catalog/defaults.toml`](catalog/defaults.toml) exporting all **8 JSON Schemas** under [`schemas/`](schemas/), `/etc/linuxbox/constants.json`, `/etc/linuxbox/i18n.json`, and Kodi `.po` strings `#32001..#32098`, verified by parity tests and anti-hardcode guards.
  - Full LinuxBox rebrand (`linuxbox-schema`, `linuxbox-cli`), unprefixed assets (`led-ctl`, `ir-mouse-daemon`, `linuxtv-init`, `mode-switch`, `web-hub`, `account-hub`), 5 editions (`fusion`, `tv`, `pcbox`, `core`, `libreelec`), and 3-layer rootfs pipeline (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`).
- **3-Track Kodi Account Router, YouTube Livre & Release CI**:
  - Offline ISO/IEC 18004 QR activation overlays (`LinuxBoxQR.*`), Google/YouTube API v3 guided wizard (`/accounts#google` intercepting `key.requirement`), zero-API-key `plugin.video.linuxbox.ytfree`, and local account vault.
  - CLI `linuxbox screen`, `linuxbox ir {capture,map,test}`, `linuxbox board probe`, compatible device matrix, and multi-edition CI release workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)).

### Fixed
- **IR Receiver Reliability & Power/Navigation Controls**:
  - Added `/dev/lirc0` (`LIRC_MODE_SCANCODE`) bypass in `ir-mouse-daemon` and `elogind` `HandlePowerKey=ignore` drop-in (`10-linuxbox-power.conf`) so Power taps reliably run soft-standby and 3-tap (`3000 ms`) shutdown instead of suspending immediately.
  - Corrected physical BTV E9 NEC scancodes (`0x40404d` Power, `0x404047` `BTN_MOUSE`, `0x404015` `KEY_TV`, `0x404016` `KEY_VIDEO`, `0x404045` `KEY_MENU`, `0x404054` `KEY_CONFIG`, `0x40401a` `KEY_HOME`, `0x404042` `KEY_BACK`, `0x40400c` `KEY_BACKSPACE`).
  - Fixed `kodi:context_menu` JSON-RPC dispatch, `<NumericInput>` BackSpace binding, video stop on Back (`Player.Stop`), Netflix folder sandbox bypass, Kodi IPC action directory isolation, and EDID `1080p60` TV vs `720p60` Blackmagic OBS selection with 48 kHz ALSA lock.
  - Preserved Disney+ (`script.module.slyguy/settings.db`), Netflix (`nf_*.sqlite3`), and YouTube (`access_manager.json` / `api_keys.json`) logins across OTA deployments.

---

## [0.1.0] - 2026-12-01

### Added
- Initial RK322x / BTV E9 (`XT-MX5_V01`) Smart-TV Kodi (`skin.linuxbox`) + Desktop OS foundation, Tri-State 100 Hz PWM LED controller with perceptual gamma 2.0 dimmer and camera optical calibration, clockless OpenRC boot (`box-performance`, `ir-remote`), U-Boot FIT cold-boot EPHY `NET` LED patcher (`patch-dtb.py --uboot-fdt`), FFmpeg V4L2-Request pipeline, and Widevine L3 compatibility shim.
