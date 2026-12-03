# About LinuxBox — Architectural Blueprint, Hardware Communication & Memory Design

> Language: **English** · [README](../../README.md) · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

---

## 1. Why a Hybrid Architecture? (Armbian BSP + 3-Layer Alpine Rootfs + Kodi VPU + Rust SSOT)

Low-cost ARMv7 TV Boxes (such as **RK3229 / BTV E9 `XT-MX5_V01`** with `1024 MiB` DDR3 and `8 GiB` internal eMMC) lack standard ACPI/UEFI tables and ship locked-down Android blobs. No single upstream distribution solves bootloader bring-up, ultra-low RAM consumption, mainline hardware video decode, and declarative multi-board maintenance together cleanly:

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ 1. BOOTLOADER & KERNEL BSP (Armbian rk322x-box + U-Boot 2026.04 + 6.18.x)  │
│    • Raw eMMC sectors (idbloader @ 64, u-boot FIT @ 16384, trust @ 24576)  │
│    • Mainline DRM/KMS, Lima Mali-400, rkvdec/hantro/rga, ALSA I2S, NEC IR  │
├────────────────────────────────────────────────────────────────────────────┤
│ 2. INIT & 3-LAYER ALPINE USERLAND (BusyBox + musl + OpenRC, clockless)     │
│    • Layer 1 `minirootfs` -> Layer 2 `core-rootfs` (~75 MB RAM)             │
│    • Layer 3 `tv-rootfs` (LinuxTV ~285 MB) / `pc-rootfs` (PCBox ~210 MB)   │
├────────────────────────────────────────────────────────────────────────────┤
│ 3. MEDIA & WEB STACK (LibreELEC V4L2-Request + Kodi 21 GBM + Web Hub :8080)│
│    • Isolated FFmpeg 6.0.1 V4L2-Request + liblinuxbox-wvcompat.so shim     │
│    • `skin.linuxbox` + `service.linuxbox.accounts` + `ytfree` (3-track UX) │
├────────────────────────────────────────────────────────────────────────────┤
│ 4. SSOT CONTROL PLANE (Rust `linuxbox-i18n` + `linuxbox-schema` + `cli`)    │
│    • Boards + Editions + Remotes + Profiles + Defaults + i18n -> 8 Schemas │
│    • Transactional SSH OTA (`deploy`), `screen`, `ir`, `board`, `dev`, `leds`│
└────────────────────────────────────────────────────────────────────────────┘
```

1. **Why Armbian for Bootloader & Kernel**: `armbian` maintains active `rk322x-box` U-Boot FIT and mainline `current-rockchip` (`6.18.x`) kernels with Lima (Mali-400), stateless V4L2-Request drivers (`rkvdec`, `hantro`), `rockchip-rga`, eMMC overlays, and DTBs. Trying to build a custom U-Boot + kernel tree per fork would stall contributors.
2. **Why Alpine Linux `armv7` (`minirootfs`) + BusyBox + OpenRC**: Debian/Ubuntu userlands spin up heavier `systemd` dependency trees and glibc baselines. Alpine's `musl` libc, BusyBox utilities, and dependency-driven **OpenRC** boot cleanly in ~75 MiB RAM (`core` edition), leaving precious RAM for `cma=128M` VPU buffers and streaming add-ons.
   - **Clockless RK322x OpenRC rule**: because low-cost TV boxes lack battery-backed RTC hardware until NTP (`chronyd`) syncs, `ota.rs` and `linuxtv-setup` normalize init-script mtimes (`2025-01-01 00:00:00`) below `/var/cache/rc/deptree` (`2025-01-01 00:00:01`) after `rc-update -u` so OpenRC never drops dependency caches across cold boots.
3. **Why LibreELEC V4L2-Request Patches Isolated in Kodi**: Kodi 21 Omega running directly on DRM/GBM skips X11 composition entirely and passes decoded `DRMPRIME` frames directly to the display plane. LinuxBox applies `LibreELEC-12.2` stateless VPU patches into `/usr/local/lib/linuxbox-ffmpeg-v4l2request` loaded strictly by [`start-linuxtv`](../assets/usr-local-bin/start-linuxtv), while desktop apps run unaffected.
4. **Why Rust (`linuxbox-schema` + `linuxbox-cli`)**: compiles all TOML truths into validated configs and ships a zero-runtime-dependency host CLI for Windows, Linux, and macOS (including Rust `ratatui` TUI, PNG/MJPEG LED computer vision, pure-Rust FDT extraction, interactive `screen` capture, and transactional SSH OTA).

---

## 2. Single eMMC Rootfs (`Fusion`) vs. Dual-Boot OS Partitions

Splitting an 8 GiB eMMC into two separate root partitions (one Linux TV OS + one Desktop OS) wastes ~2.5–3.5 GiB duplicating `/lib/modules`, `/lib/firmware`, Python, BusyBox, Wi-Fi config, SSH keys, LED rules, and fonts.

Instead, **LinuxBox Fusion** keeps a **single ext4 root filesystem** built from additive layers (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`) with one shared `/etc/linuxbox/` SSOT directory:
- **Boot menu (`/extlinux/extlinux.conf`)**: defaults to **`LABEL LinuxTV_Kodi` (`DEFAULT LinuxTV_Kodi`, `linuxbox.mode=linuxtv`)**, with **`LABEL PCBox_Desktop` (`linuxbox.mode=pcbox`)** selectable at boot if desired.
- **Hot session switching (~3 seconds)**: [`mode-switch`](../assets/usr-local-bin/mode-switch) updates `/etc/linuxbox/default-mode` (`linuxtv` <-> `pcbox`) and restarts only the foreground VT1 session via `autologin` + `kill -HUP 1` + Kodi/X11 handoff. **All user streaming logins, Wi-Fi profiles, Web Hub tools, and hardware LEDs stay unified.**
- **Users who only want one mode** don't carry the other layer at all: pick `--target tv` (`~285 MB` RAM) or `--target pcbox` (`~210 MB` RAM).

---

## 3. How LinuxBox Communicates with ARM Hardware

| Subsystem | Kernel / Bus Interface | User-Space Controller & Safety Rules |
| :--- | :--- | :--- |
| **Front-Panel LEDs** | `/dev/gpiochip0..3` character ioctls + `/sys/kernel/debug/pinctrl/.../pinmux-pins` + `/sys/class/leds/working` | [`led-ctl`](../assets/usr-local-bin/led-ctl) unbinds kernel `gpio-leds`, enforces `protected_gpios` + `RK322X_CRITICAL_BUS_PINS` + `gpiochip2:0..6` ban, drives strict `high \| low \| hiz` (with `low -> high -> hiz` release rule against RK3229 DDR latches), and runs 100 Hz sleep-based PWM + gamma 2.0 dimmer. |
| **IR Remote** | `/dev/lirc*` (`LIRC_MODE_SCANCODE`) + `/dev/input/event*` + `elogind` `HandlePowerKey=ignore` | [`ir-mouse-daemon`](../assets/usr-local-bin/ir-mouse-daemon) reads raw LIRC scancodes & keymaps, hot-reloads `/etc/linuxbox/ir-overrides.json` (1-to-1 dynamic Kodi/Web Hub mapper protecting nav keys), executes dual-mode semantic actions, and guards soft-standby vs 3-tap shutdown (`3000 ms`). |
| **Display & GPU** | `/dev/dri/card0` (DRM/KMS + EDID parser) + `/sys/class/devfreq/20000000.gpu` (Lima) | [`linuxtv-init`](../assets/usr-local-bin/linuxtv-init) inspects connected monitor DTD pixel clocks (`pclk <= 75000 kHz` forces `720p60` for legacy capture cards; `> 75000 kHz` chooses `1080p60`), while `start-linuxtv` configures Mali-400 `simple_ondemand` with `50 ms` polling. |
| **Hardware VPU** | `/dev/video0` (`rga`), `/dev/video1` (`rkvdec`), `/dev/video2` (enc), `/dev/video3` (`hantro`), `/dev/dma_heap/*` | [`assets/etc/udev/99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) grants `video`/`render` group permissions; Kodi 21 renders `DRMPRIME` zero-copy frames and falls back automatically to Cortex-A7 CPU decoding for unsupported streams or Widevine L3 software decrypt. |
| **Audio HDMI** | ALSA `/dev/snd/*` (`CARD=HDMI`, I2S0 `100c0000.i2s0`) | LinuxTV stops `pulseaudio` and locks `48000 Hz`, `2.0` (`channels=1`), `config=1` (Fixed), `passthrough=false`, `streamsilence=1` so TVs and OBS HDMI capture cards receive continuous clock-locked PCM. |
| **SARADC / Recovery Button** | `rockchip-saradc` / `adc-keys` / `gpiochip3:25` | Configured via `[buttons]` in `boards/<board>.toml`; guards against destructive maskrom triggers unless explicitly allowed. |
| **eMMC Flasher** | USB OTG Maskrom (`VID 2207 / PID 320b`) | [`builder_cmd.rs`](../crates/linuxbox-cli/src/builder_cmd.rs) uploads `rk322x_miniloader_at_v2.56.bin` via `rkdeveloptool db` before `wl 0x0 <img_raw>` and `rd`. |

---

## 4. RAM & Storage Optimization on 1 GiB RK3229 Boxes

- **Zero background bloat**: desktop/server metapackage noise (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`) is stripped both in [`builder/build-image.sh`](../builder/build-image.sh) and by `linuxbox deploy`, freeing resident RSS and keeping OpenRC boot fast.
- **`zram` (`lz4`, `384 MiB`, `swappiness=35`) without eMMC wear**: [`box-performance`](../assets/init.d/box-performance) disables disk swap (`disable_emmc_swap = true`) and keeps compressed swap exclusively in RAM (`core-rootfs` tuning via `/etc/linuxbox/runtime.env`).
- **On-demand foreground isolation**: starting in **LinuxTV** means `Xorg`, `e16`, `tint2`, and web browsers stay **0 MB** in RAM while watching TV (`~309 MB` free / `~608 MB` available right after boot on `970 MiB` total Linux RAM).
- **Bounded Kodi read-ahead & contiguous CMA**: `cma=128M` kernel reservation pairs with a bounded `40 MiB` (`41943040` bytes) Kodi stream buffer so 1080p Widevine playback never triggers OOM thrashing.
