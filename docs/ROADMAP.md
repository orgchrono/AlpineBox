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

## Upcoming Milestones (What's Next)

### 1. Multi-Board Hardware Bring-Up
- Convert template boards (`a95x-r1`, `mxq-4k`, `rk3229-xms6`) from reference specs into optically calibrated + thermal-verified boards using `linuxbox board probe` and `linuxbox leds calibrate --camera`.
- Expand `sources.toml` + `boards/` abstractions toward additional affordable ARM TV Box SoCs (`RK3318`/`RK3328`, Allwinner `H616`/`H3`, Amlogic `S905X*`) without breaking RK3229 invariants.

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
