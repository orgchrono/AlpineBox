# LinuxBox — Operational Guardrails & SSOT Contract (RK322x / Multi-Board)

> Language: **English** · [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md)

This repository is managed as a **Single Source of Truth (SSOT)**. Keep these rules active across all code changes, hardware tuning, AI agent skills, documentation updates, and OTA/eMMC deployments.

---

## 1. SSOT Source of Truth & Canonical Artifacts

- **Workspace & Schemas (`crates/linuxbox-schema`, `crates/linuxbox-i18n`, `crates/linuxbox-cli`, `schemas/`)**:
  - Any public struct change in `crates/linuxbox-schema/src/*.rs`, `crates/linuxbox-i18n/src/lib.rs`, [`catalog/defaults.toml`](catalog/defaults.toml), or `i18n/*.toml` **requires** regenerating all 8 JSON Schemas under `schemas/` (`board`, `config`, `defaults`, `edition`, `i18n`, `profile`, `remote`, `sources`) via:
    ```sh
    cargo run -p linuxbox-cli -- schema export --out schemas
    ```
- **Declarative Catalogs & Native i18n**:
  - [`catalog/defaults.toml`](catalog/defaults.toml): canonical defaults, network ports, `/etc/linuxbox/` paths, IR/LED timings, and hardware bounds rendered to `/etc/linuxbox/constants.json`.
  - `i18n/{en-US,pt-BR,es-ES}.toml`: compile-time verified localization dictionaries compiled natively into [`crates/linuxbox-i18n`](crates/linuxbox-i18n) and exported to `/etc/linuxbox/i18n.json` (plus Kodi `skin.linuxbox` `.po` catalogs). All locales must maintain identical keys and `{placeholder}` sets.
  - `boards/<board>.toml`: defines `[storage]`, `[boot]`, `[audio]`, `[display]`, `[performance]`, `[wifi]`, `[memory]`, `[buttons]`, `[ir]`, `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]` (14 semantic roles), and `[[led_states]]`. Behavior presets live in [`boards/presets/led-behaviors.toml`](boards/presets/led-behaviors.toml).
  - `editions/<edition>.toml`: defines the 5 build/runtime editions — `fusion` (default, dual-mode starting in `linuxtv`), `tv`, `pcbox`, `core`, and `libreelec` — with `[boot]` / `default_mode` and 3-layer `rootfs_layers` (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`).
  - `remotes/<remote>.toml`: declares IR protocol, scancodes, and dual-mode semantic `[actions.linuxtv]` vs `[actions.pcbox]` mappings rendered to `/etc/linuxbox/ir-actions.json`.
  - `profiles/*.toml` & [`sources.toml`](sources.toml): declare OpenRC services, package bundles, and pinned upstream sources (`[armbian]`, `[rootfs]`, `[images.*]`, `[rkbin]`, `[kodi]`), verified by `validate_sources()` and rendered to `/etc/linuxbox/sources.json`.
  - `linuxbox.toml` (generated locally from [`linuxbox.example.toml`](linuxbox.example.toml) via `linuxbox init`, git-ignored alongside `.linuxbox/`).
- **Zero Hardcode Rule**: never hardcode board IDs (`btv-e9-xt-mx5`, `RK3229`), ports (`8080`, `8085`), legacy `/tmp/linuxbox-kodi-action.json`, ALSA sinks, capture ceilings, Kodi cache sizes, CPU/GPU governors, IR scancodes, thermal thresholds, or unlocalized UI prose in Rust CLI code or target scripts. Consume `DEFAULTS`/`linuxbox_i18n` in Rust and `/etc/linuxbox/{constants,i18n,ir-actions}.json` + `/etc/linuxbox/runtime.env` in target scripts (enforced by `ssot_guard_tests` & `test_ssot_integrity.py`).
- **Unprefixed Canonical Target Assets (`assets/`)**:
  - Active daemons and tools live cleanly without legacy prefixes (`led-ctl`, `ir-mouse-daemon`, `linuxtv-init`, `start-linuxtv`, `linuxtv-setup`, `mode-switch`, `web-hub`, `account-hub`, `autologin`). OpenRC services use canonical names (`box-performance`, `ir-remote`, `boot-ready`). Never reintroduce `btv-*` artifacts, `legacy/btv.sh`, bloat daemons (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`), or raw `/dev/mem` GPIO pokes.
- **OpenRC Clockless RK322x Rule**: whenever OpenRC init scripts change on RTC-less RK322x boards, rebuild `/var/cache/rc/deptree` via `rc-update -u` ensuring `deptree` mtime (`2025-01-01 00:00:01`) exceeds init scripts (`2025-01-01 00:00:00`).

---

## 2. Critical Hardware Guardrails (RK3229 / BTV E9)

- **Forbidden Pins in Probe / Calibration / LEDs**:
  1. All `[[protected_gpios]]` in SSOT (`1:3` `spk-en`, `1:11` IR receiver, `1:17` SD card-detect, `2:11` `vdd-hdmi-phy-regulator`, `2:26` Wi-Fi reset, `3:20`/`3:22` USB Host/OTG 5V, `3:25` Reset/Maskrom button).
  2. All `RK322X_CRITICAL_BUS_PINS` in `led-ctl` (SDMMC `1:16..21`, eMMC `1:22..31` + `2:7`, UART2 `1:10..11`).
  3. **`gpiochip2:0..6`**: input-only 8 mA pads adjacent to eMMC/NAND — **never** test in `free_unclaimed` / `--all-free` sweeps.
  4. Any pin with `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins` (I2S, HDMI I2C/CEC/HPD, PWM1/PWM2, SPDIF).
- **RK3229 Hi-Z Latch Rule**: closing `/dev/gpiochip*` does **not** revert `SWPORTA_DDR` back to input. Always transition `low -> high -> hiz` (or `hiz_others=true` in `--gpio-rpc`) before `release_pin()`.
- **U-Boot FIT Cold-Boot `NET` LED Patch Guardrails (`builder/patch-dtb.py --uboot-fdt`)**:
  - Back up the first 4 MiB of `/dev/mmcblk2` both on the box (`/var/backups/linuxbox/emmc_bootloader_4mb_orig.img`) and locally (`.linuxbox/backups/`) before writing any U-Boot FIT sectors.
  - Validate updated FIT header exact byte length (`== 1536`) and `dtc` recompile of `fdt-1` (`<= 65536` bytes) before `dd` to `0x40000` / `0x184200`.
  - Disable `ethernet@30200000` **only** inside U-Boot `fdt-1` — never disable Ethernet in Linux's `/boot/rk322x-box*.dtb`.

---

## 3. LinuxTV, PCBox, Streaming Sessions & Audio Invariants

- **Dual-Mode Invariant (`Fusion`)**: `LinuxTV` (`kodi-gbm`) is the default foreground session (`DEFAULT LinuxTV_Kodi`); `PCBox` (`E16 + Web Hub :8080`) opens on demand via Kodi Home/Power menu, Web Hub, IR (`BTN_MOUSE`/`KEY_F6`), or `mode-switch pcbox`, and returns to `LinuxTV` via IR (`KEY_TV`/`KEY_VIDEO`) or `mode-switch linuxtv`.
- **Never wipe user streaming logins**: `linuxtv-init`, `ota.rs`, and deploy scripts must **never** delete or reset Disney+ (`script.module.slyguy/settings.db` `userdata_*`), Netflix (`plugin.video.netflix/database/nf_*.sqlite3`), or YouTube (`access_manager.json` / `api_keys.json`) tokens/sessions.
- **Preserve OBS 48 kHz ALSA HDMI Audio**: LinuxTV mode stops `pulseaudio`, launches `kodi-gbm --audio-backend=alsa`, and enforces `48000 Hz`, `channels=1` (2.0), `config=1` (Fixed), `passthrough=false`, `streamsilence=1`.
- **Governor Safety**: never force `performance` unconditionally on Mali-400 GPU; keep `simple_ondemand` with fast `LINUXBOX_GPU_POLLING_MS=50` scaling to `500 MHz` under load.

---

## 4. LED Controller, PWM & Dimmer (`led-ctl`)

- `LedPinDrive.state` stays strictly `high | low | hiz` (verified electrically via `debugfs`); PWM is `duty: Some(1..=99)` (`high@<duty>` in `/etc/linuxbox/leds.conf`).
- `PwmController` runs at 100 Hz using pure `time.sleep` (zero busy-wait loops; `0%` CPU on static pins).
- Global dimmer (`intensity_pct` `5..100`) and standby dimmer (`standby_intensity_pct` `5..100`) use perceptual gamma 2.0 (`(pct/100)^2` for `pct < 100`).
- `ir-mouse-daemon` must call `led-ctl --shutdown` (never `--standby`) right before `/sbin/poweroff`.
- For `led-ctl --gpio-rpc`, validate `sudo` ahead of `exec` so passwords never enter JSON-line `stdin`.

---

## 5. Line Endings, Windows Build Env & Verification Gates

- **Pure LF (`\n`)**: every tracked text file under `.agents/`, `.github/`, `assets/`, `boards/`, `builder/`, `catalog/`, `crates/`, `docs/`, `editions/`, `i18n/`, `profiles/`, `remotes/`, `schemas/`, `tests/`, `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `sources.toml`, and `linuxbox.example.toml` **must** use `\n`.
- **Windows Cargo**: keep `%USERPROFILE%\.cargo\bin` in `PATH` or invoke `cargo.exe` directly; set `PYTHONDONTWRITEBYTECODE=1` (`python -B`) for Python runs. Clear `LINUXBOX_ASKPASS_*` / `BTV_ASKPASS_*` environment variables before invoking `linuxbox` SSH subcommands.
- **Mandatory Pre-Commit Checks**:
  1. `cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas` (`git diff --exit-code schemas/`)
  2. `cargo run -p linuxbox-cli -- --lang <en-US|pt-BR|es-ES> --config linuxbox.example.toml validate`
  3. `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`
  4. `python -B -m unittest discover -s tests/python -v`
  5. `bash -n` on POSIX scripts under `builder/`, `assets/init.d/`, and `assets/usr-local-bin/`
  6. Remove `__pycache__/`, `.pyc`, and temporary files in `.linuxbox/` (`target/`, `.linuxbox/`, and local `linuxbox.toml` are never committed).
