# AlpineBox SSOT Architecture & Multi-Board Ecosystem

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

AlpineBox eliminates scattered magic values, environment assumptions, and distro hardcoding by compiling **every hardware, display, audio, performance, LED, IR, and package setting from typed Rust TOML definitions** (`crates/btv-schema`) into exported JSON Schemas (`schemas/*.schema.json`) and rendered target artifacts (`/etc/btv/runtime.env`, `/etc/btv/leds.conf`, `build-plan.json`, overlays, and `extlinux.conf`).

---

## 1. The Four SSOT Layers

| Source File(s) | Rust Struct (`btv-schema`) | Exported JSON Schema | Purpose |
| :--- | :--- | :--- | :--- |
| `boards/<board>.toml` | `BoardSpec` | `schemas/board.schema.json` | Hardware truth: SoC, RAM, eMMC LBAs, `[boot]`, `[audio]`, `[display]`, `[performance]`, `[wifi]`, `[memory]`, `[buttons]`, `[ir]`, `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]`, `[[led_states]]` |
| `profiles/<profile>.toml` | `ProfileSpec` | `schemas/profile.schema.json` | Role bundles: `packages.{alpine,debian}_{required,optional}`, `[openrc]` runlevels (`sysinit`, `boot`, `default`), `[[hub_links]]` |
| `sources.toml` | `SourcesManifest` | `schemas/sources.schema.json` | Pinned upstream URLs, SHA-256 digests, GitHub API fallback selectors, Rockchip `rkbin` loader, and Kodi/Widevine repos |
| `btv.toml` (from `btv.example.toml`) | `UserConfig` | `schemas/config.schema.json` | Local machine choices: selected `board` + `profiles`, `[device]` SSH/hostname, `[desktop]` (`locale`, keymaps, theme, browser, audio, hub port), `[leds]` preset/overrides, `[power]` IR action |

---

## 2. Board Schema Sections (`boards/*.toml`)

Every board file under `boards/` supports uniform defaults with `#[serde(default)]` for backwards compatibility and strict validation in `crates/btv-schema/src/validate.rs`:

### `[storage]` & `[boot]`
- Defines storage type (`emmc` / `nand` / `sd`), overlay (`emmc`), raw eMMC bootloader LBAs (`lba_idbloader = 64`, `lba_uboot_fit = 16384`, `lba_trust = 24576`, `lba_boot_part = 32768`), DTB filenames (`dtb`, `fallback_dtb`), initial kernel HDMI cmdline (`hdmi_mode = "video=HDMI-A-1:1280x720@60e"`), CMA reservation (`cma_mb`), and Xorg driver (`fbdev` / `modesetting`).

### `[audio]`
Rendered into `/etc/btv/runtime.env` (`BTV_ALSA_HDMI_DEVICE`, `BTV_AUDIO_SAMPLE_RATE`):
- `alsa_hdmi_device`: ALSA output target used by Kodi (`ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)`).
- `sample_rate`: fixed PCM rate (`48000` Hz — critical for capture cards and TVs).
- `channels`: stereo (`2`).

### `[display]`
Rendered into `/etc/btv/runtime.env` (`BTV_HDMI_MODE`, `BTV_LEGACY_CAPTURE_MAX_PCLK_KHZ`, `BTV_BOOT_TIMEOUT_DS`) and `extlinux.conf`:
- `kodi_hdmi_profile`: `"auto"` (default EDID probing: `1080p60` on TVs, `720p60` on legacy Blackmagic `BMD HDMI` capture cards) or explicit override `"1080p60"`, `"1080p30"`, `"720p60"`.
- `legacy_capture_max_pclk_khz`: DTD pixel-clock ceiling (`75000` kHz) distinguishing legacy 1080p30/720p60 capture cards from true 1080p60 TVs (`148500` kHz+).
- `boot_timeout_ds`: Extlinux menu timeout in deciseconds (`10` = 1.0 s) reducing pre-kernel boot delay and U-Boot EPHY dwell time.

### `[performance]`
Rendered into `/etc/btv/runtime.env` (`BTV_CPU_GOVERNOR`, `BTV_GPU_GOVERNOR`, `BTV_GPU_POLLING_MS`, `BTV_THERMAL_WARN_HIGH_C`, `BTV_THERMAL_WARN_CLEAR_C`, `BTV_KODI_CACHE_MB`):
- `cpu_governor`: preferred CPUFreq governor (`"schedutil"`, with safe fallback to `"ondemand"` when the running kernel lacks `schedutil`).
- `gpu_governor`: Mali devfreq governor (`"simple_ondemand"`). Note: `"performance"` is avoided because continuous 500 MHz GPU lock shares the 5V thermal/power envelope with Wi-Fi and heats RK3229 needlessly at idle.
- `gpu_polling_ms`: devfreq polling interval in ms (`50` ms ramps Mali-400 rapidly to 500 MHz during UI animation and video decode).
- `thermal_warn_high_c` / `thermal_warn_clear_c`: hysteresis thresholds (`88` °C warn / `82` °C clear) read by `btv-led-ctl`.
- `kodi_cache_mb`: Kodi `advancedsettings.xml` memory buffer (`40` MiB = `41943040` bytes with `readfactor=6.0`, `chunksize=131072`).

### `[ir]`, `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]`, `[[led_states]]`
- Zero hardcoded pin numbers or scancodes in runtime scripts:
  - `BTV_IR_KEYMAP`, `BTV_POWER_SCANCODES`, `BTV_IR_POWER_ACTION`, and `BTV_POWER_TRIPLE_TAP_WINDOW_MS` drive `btv-ir-mouse-daemon` and `btv-start-linuxtv`.
  - `[[protected_gpios]]`, `[[leds]]`, `[led_semantics]`, `[[led_states]]`, and `btv.toml` `[leds]` render `/etc/btv/leds.conf` and DTS overlays (`btv leds gen-dts`), consumed identically by `btv-led-ctl` and `builder/patch-dtb.py`.

---

## 3. Existing Board Catalog

AlpineBox ships validated/template board definitions under [`boards/`](../boards/):

| Board ID | Target Hardware | SoC | RAM | Special Notes |
| :--- | :--- | :--- | :--- | :--- |
| `btv-e9-xt-mx5` | **BTV E9 / R29 (`XT-MX5_V01`)** | RK3229 | 1024 MB | Dual bi-color Power (`3:21`+`0:1`) & Net (`2:8`+`2:14`) PWM truth table, `ssv6051p` Wi-Fi, NEC IR (`btv_e9.toml`), U-Boot FIT silent-NET patch verified |
| `a95x-r1` | **A95X R1 (RK322x variant)** | RK3229 | 1024 MB | Single-wire / alternate RK322x eMMC TV box layout |
| `mxq-4k` | **MXQ 4K RK3229 (`R329Q`)** | RK3229 | 1024 MB | Classic R329Q reference (`rk322x-led-conf1`) |
| `rk3229-xms6` | **RK3229 XMS6 (`S6/XMS6`)** | RK3229 | 1024 MB | Fallback DTB donor and XMS6 board profile |

---

## 4. Runtime Rendering Flow

```text
boards/<board>.toml ─┐
profiles/*.toml ─────┼─► crates/btv-schema (validate + resolve) ─► .btv/stage/
btv.toml ────────────┤                                              ├── etc/btv/runtime.env
sources.toml ────────┘                                              ├── etc/btv/leds.conf
                                                                    ├── etc/btv/sources.json
                                                                    ├── etc/asound.conf
                                                                    ├── etc/sysctl.d/99-btv.conf
                                                                    ├── etc/btv/leds-overlay.dts
                                                                    └── build-plan.json
```

All generated files use pure LF (`\n`). Whenever any field in `crates/btv-schema/src/*.rs` changes:
1. Run `cargo run -p btv-cli -- schema export --out schemas`.
2. Verify `cargo test --workspace` and `btv validate --config btv.example.toml`.

---

## 5. Adding a New TV Box / Board

1. Copy an existing closest match in `boards/`:
   ```sh
   cp boards/btv-e9-xt-mx5.toml boards/my-rk322x-box.toml
   ```
2. Update `id`, `name`, `soc`, `ram_mb`, `dtb_hints`, `[boot]`, `[wifi]`, `[[protected_gpios]]`, and `[[leds]]`.
3. If your hardware LEDs are unknown, leave `[[leds]]` minimal, keep critical pins in `[[protected_gpios]]`, deploy, and run optical calibration:
   ```sh
   btv leds inspect --host <BOX_IP>
   btv leds electrical-probe --host <BOX_IP>
   btv leds calibrate --host <BOX_IP> --apply-board
   ```
4. Capture your IR remote scancodes and store a keymap TOML in `assets/etc/rc_keymaps/<board>.toml`, referencing `keymap = "<board>.toml"` under `[ir]`.
5. Point `btv.toml` (`board = "my-rk322x-box"`), validate (`btv validate`), and deploy (`btv deploy --host <BOX_IP>`).
