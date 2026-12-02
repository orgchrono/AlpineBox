# AlpineBox — Operational Guardrails & SSOT Contract (RK322x / Multi-Board)

> Language: **English** · [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md)

This repository is managed as a **Single Source of Truth (SSOT)**. Keep these rules active across all code changes, hardware tuning, documentation updates, and OTA/eMMC deployments.

---

## 1. SSOT Source of Truth & Canonical Artifacts

- **Board Hardware Definitions (`boards/<board>.toml`)**: defines `[storage]`, `[boot]`, `[audio]`, `[display]`, `[performance]`, `[wifi]`, `[memory]`, `[buttons]`, `[ir]`, `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]` (14 semantic roles), and `[[led_states]]`. Behavior presets live in [`boards/presets/led-behaviors.toml`](boards/presets/led-behaviors.toml).
- **Profiles & Local Configuration (`profiles/*.toml`, `sources.toml`, `btv.example.toml`)**: `btv.toml` is local/git-ignored (`btv init`). [`sources.toml`](sources.toml) (`sources.toml` -> `schemas/sources.schema.json` -> `/etc/btv/sources.json`) is the single upstream manifest for Armbian, Nura/Alpine, LibreELEC/Kodi, and Rockchip `rkbin`, verified by `validate_sources()` and documented in [`docs/UPSTREAM-REFERENCES.md`](docs/UPSTREAM-REFERENCES.md).
- **Zero Hardcode Rule**: never hardcode board names (`RK3229`, `btv-e9`), UI copy, ALSA devices, capture ceilings, cache sizes, CPU/GPU governors, or thermal thresholds in scripts or skin XML when SSOT runtime env (`/etc/btv/runtime.env`) or Kodi `.po` localization applies.
- **Schema Synchronization**: any public struct change in `crates/btv-schema/src/{board,config,profile,render,validate}.rs` **requires** regenerating `schemas/*.schema.json` via:
  ```sh
  cargo run -p btv-cli -- schema export --out schemas
  ```
- **Target Assets (`assets/`)**: `assets/usr-local-bin/btv-led-ctl` (`v0.9.4+`) is the sole active LED controller — never reintroduce raw `/dev/mem` writes or manual edits inside `legacy/btv.sh`.
- **OpenRC Clockless RK322x Rule**: whenever OpenRC init scripts change on RTC-less RK322x boards, rebuild `/var/cache/rc/deptree` via `rc-update -u` ensuring `deptree` timestamp (`2025-01-01 00:00:01`) exceeds init scripts (`2025-01-01 00:00:00`).

---

## 2. Critical Hardware Guardrails (RK3229 / BTV E9)

- **Forbidden Pins in Probe / Calibration / LEDs**:
  1. All `[[protected_gpios]]` in SSOT (`1:3` `spk-en`, `1:11` IR receiver, `1:17` SD card-detect, `2:11` `vdd-hdmi-phy-regulator`, `2:26` Wi-Fi reset, `3:20`/`3:22` USB Host/OTG 5V, `3:25` Reset/Maskrom button).
  2. All `RK322X_CRITICAL_BUS_PINS` in `btv-led-ctl` (SDMMC `1:16..21`, eMMC `1:22..31` + `2:7`, UART2 `1:10..11`).
  3. **`gpiochip2:0..6`**: input-only 8 mA pads adjacent to eMMC/NAND — **never** test in `free_unclaimed` / `--all-free` sweeps.
  4. Any pin with `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins` (I2S, HDMI I2C/CEC/HPD, PWM1/PWM2, SPDIF).
- **RK3229 Hi-Z Latch Rule**: closing `/dev/gpiochip*` does **not** revert `SWPORTA_DDR` back to input. Always transition `low -> high -> hiz` (or `hiz_others=true` in `--gpio-rpc`) before `release_pin()`.
- **U-Boot FIT Cold-Boot `NET` LED Patch Guardrails (`builder/patch-dtb.py --uboot-fdt`)**:
  - Back up the first 4 MiB of `/dev/mmcblk2` both on the box (`/var/backups/btv/emmc_bootloader_4mb_orig.img`) and locally (`.btv/backups/`) before writing any U-Boot FIT sectors.
  - Validate updated FIT header exact byte length (`== 1536`) and `dtc` recompile of `fdt-1` (`<= 65536` bytes) before `dd` to `0x40000` / `0x184200`.
  - Disable `ethernet@30200000` **only** inside U-Boot `fdt-1` — never disable Ethernet in Linux's `/boot/rk322x-box-btv.dtb`.

---

## 3. LinuxTV, Streaming Sessions & Audio Invariants

- **Never wipe user streaming logins**: `btv-linuxtv-init` and deploy scripts must **never** delete or reset Disney+ (`script.module.slyguy/settings.db` `userdata_*`) or Netflix (`plugin.video.netflix/database/nf_*.sqlite3`) tokens/sessions.
- **Preserve OBS 48 kHz ALSA HDMI Audio**: LinuxTV mode kills `pulseaudio`, launches `kodi-gbm --audio-backend=alsa`, and enforces `48000 Hz`, `channels=1` (2.0), `config=1` (Fixed), `passthrough=false`, `streamsilence=1`.
- **Governor Safety**: never force `performance` unconditionally on Mali-400 GPU; keep `simple_ondemand` with fast `BTV_GPU_POLLING_MS=50` scaling to `500 MHz` under load.

---

## 4. LED Controller, PWM & Dimmer (`btv-led-ctl`)

- `LedPinDrive.state` stays strictly `high | low | hiz` (verified electrically via `debugfs`); PWM is `duty: Some(1..=99)` (`high@<duty>` in `/etc/btv/leds.conf`).
- `PwmController` runs at 100 Hz using pure `time.sleep` (zero busy-wait loops; `0%` CPU on static pins).
- Global dimmer (`intensity_pct` `5..100`) and standby dimmer (`standby_intensity_pct` `5..100`) use perceptual gamma 2.0 (`(pct/100)^2` for `pct < 100`).
- `btv-ir-mouse-daemon` must call `btv-led-ctl --shutdown` (never `--standby`) right before `/sbin/poweroff`.
- For `btv-led-ctl --gpio-rpc`, validate `sudo` ahead of `exec` so passwords never enter JSON-line `stdin`.

---

## 5. Line Endings, Windows Build Env & Verification Gates

- **Pure LF (`\n`)**: every file under `assets/`, `boards/`, `crates/`, `docs/`, `profiles/`, `schemas/`, `tests/`, `builder/`, `README.md`, and `AGENTS.md` **must** use `\n`.
- **Windows Cargo**: keep `%USERPROFILE%\.cargo\bin` in `PATH` or invoke `cargo.exe` directly; set `PYTHONDONTWRITEBYTECODE=1` for Python runs.
- **Mandatory Pre-Commit Checks**:
  1. `btv validate --config btv.example.toml`
  2. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`
  3. `python -B -m unittest discover -s tests/python -v`
  4. `bash -n` on POSIX scripts under `scripts/` and `assets/`
  5. Remove `__pycache__/`, `.pyc`, and temporary files in `.btv/` (`target/`, `.btv/`, `btv.toml` are never committed).
