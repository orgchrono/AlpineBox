# LinuxBox Roadmap & What's Next

> Language: **English** · [README](../../README.md) · [Architecture Blueprint](ABOUT.md) · [Contributing](../CONTRIBUTING.md)

This document tracks verified milestones in the LinuxBox migration and the active technical priorities ahead.

---

## Completed Foundation (`v2.x` LinuxBox SSOT Transition)

- **Canonical LinuxBox Identity & Unprefixed Userland**: unified CLI (`linuxbox`), `crates/linuxbox-schema`, `crates/linuxbox-cli`, `/etc/linuxbox/*`, OpenRC services (`box-performance`, `ir-remote`, `boot-ready`), and target binaries (`led-ctl`, `ir-mouse-daemon`, `linuxtv-init`, `start-linuxtv`, `linuxtv-setup`, `mode-switch`, `web-hub`, `account-hub`, `autologin`).
- **5 Declarative Editions + 3-Layer Rootfs Builder**: [`editions/*.toml`](../editions/) (`fusion`, `tv`, `pcbox`, `core`, `libreelec`) backed by cached `minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs` assembly in [`builder/build-image.sh`](../builder/build-image.sh).
- **LinuxTV-First Dual Mode + PCBox Switching**: [`editions/fusion.toml`](../editions/fusion.toml) defaults boot and foreground runtime to **LinuxTV** (`DEFAULT LinuxTV_Kodi`) with seamless **PCBox** launch from Kodi Home, Kodi Power Menu (`DialogButtonMenu.xml`), Web Hub `:8080`, or IR buttons (`BTN_MOUSE` / `KEY_F6`).
- **Dual-Mode IR Schema (`remotes/*.toml`)**: exported `schemas/remote.schema.json` + `ir-actions.json` binding mode-aware actions for both `linuxtv` and `pcbox`.
- **Host Bring-Up & QA Tooling**: live SSH subcommands `linuxbox screen`, `linuxbox ir {capture,map,test}`, and `linuxbox board {list,probe}`, alongside WSL2 `rkdeveloptool db` flash support and `.agents/skills/*`.

---

## Completed Milestones (`v0.2.0` Release)

- **Zero-Hardcode SSOT & Native i18n (`crates/linuxbox-i18n` + `catalog/defaults.toml`)**: centralized runtime ports, `/etc/linuxbox/` paths, IR/LED bounds, and 3-locale dictionaries (`en-US`, `pt-BR`, `es-ES`) verified by compile-time keys/placeholders, 8 exported JSON Schemas (`schemas/*.schema.json`), and anti-hardcode CI guards (`ssot_guard_tests`, `test_ssot_integrity.py`).
- **Multi-ARM Intra-Box Probing & Starter ARM64 Profiles**: implemented `/usr/local/bin/hw-probe` (`RK322x`/`RK33xx`/`RK35xx`, Allwinner `H3`/`H6`/`H616`/`H313`, Amlogic `S905*`, Broadcom), `linuxbox board match --host <IP>`, generalized `validate_gpio_pin` bounds, and starter manifests [`rk3318-box.toml`](../boards/rk3318-box.toml), [`h616-tvbox.toml`](../boards/h616-tvbox.toml), and [`amlogic-s905x3.toml`](../boards/amlogic-s905x3.toml).
- **Developer Mode & Live Web Hub Diagnostics (`/dev`)**: added `linuxbox dev {status,enable,disable,export-remote}`, Kodi Quick Menu Developer Mode entry (`$LOCALIZE[32098]`), and Web Hub `/dev` with cached hardware telemetry, 2s Live IR Monitor, sanitized logs (`/api/dev/logs`), and `board.toml` / `remote.toml` downloads.
- **Kodi-Embedded Dynamic 1-to-1 IR Mapper & `/dev/lirc0` Reliability**: direct `LIRC_MODE_SCANCODE` bypass, `elogind` `HandlePowerKey=ignore` drop-in, real BTV E9 NEC keymap fixes (`0x40404d` Power, `0x404047` Mouse, `0x404015` TV, `0x404054` Config, `0x40400c` BackSpace), window-aware `kodi:context_menu`, and hot-reloaded `/etc/linuxbox/ir-overrides.json` inside `DialogButtonMenu.xml` (`$LOCALIZE[32097]`).

---

## Upcoming Milestones (`v0.3.0+`)

### 1. Multi-Arch Image Builder & Live ARM64 Hardware Bring-Up
- Parameterize `sources.toml` and `builder/build-image.sh` (`rootfs.arch`, `qemu-aarch64-static`, SoC bootloader LBA offsets) to emit native `.img` artifacts for `rk3318-box`, `h616-tvbox`, and `amlogic-s905x3`, and optically calibrate `a95x-r1`, `mxq-4k`, and `rk3229-xms6`.

### 2. Automated OBS Visual Regression & Capture Card Matrix
- Extend `linuxbox screen --mode obs` beyond HTTP snapshot download to native OBS Studio WebSocket v5 (`port 4455`) scene frame capture directly inside `linuxbox test --suite linuxtv`.
- Build a golden screenshot regression suite verifying localization (`en_gb`, `pt_br`, `es_es`), offline QR overlay geometry (`LinuxBoxQR.*`), and zero overscan/cutoffs across `1080p60` TVs and `720p60` Blackmagic `BMD HDMI`.

### 3. Pre-Built Multi-Edition Release Artifacts & OTA Manifests
- Ship compressed `.img.xz` artifacts and SHA-256 verification metadata (`releases-manifest.json`) across all 5 editions via [`.github/workflows/build-image.yml`](../.github/workflows/build-image.yml) and [`.github/workflows/release.yml`](../.github/workflows/release.yml).
- Add `linuxbox flash --edition <fusion|tv|pcbox|core|libreelec>` remote artifact lookup using `releases-manifest.json` so end users can flash straight to eMMC without running Docker/WSL rootfs builds locally.

### 4. Community Remote & Account Hub Polish
- Expand `remotes/` with pre-captured profiles for common Android TV Box IR handsets (`generic-android-tvbox.toml`, MXQ/TX3/X96 variants) testable via `linuxbox ir capture` + `linuxbox ir test`.
- Further streamline Google Cloud / YouTube OAuth setup diagnostics and single-QR companion flow feedback between Kodi TV dialogs and the Web Hub `/accounts` UI.

### 5. Lightweight DRM/Wayland Option for PCBox
- Evaluate minimal compositor (`cage` / `labwc` atop Mesa Lima DRM) as an optional alternative to `Xorg + E16` inside `pc-rootfs`, reducing mode-switch handoff latency and avoiding legacy X11 framebuffer overhead when Mesa Gallium supports the target SoC cleanly.
