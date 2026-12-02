# AlpineBox — SSOT Multi-Board Orchestrator & LinuxTV Platform for Rockchip RK322x

> Language: **English** · [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md)

**AlpineBox** is a modular, reproducible, zero-hardcode **Single Source of Truth (SSOT)** operating system and CLI orchestrator (`Windows`, `Linux`, `macOS`) for Rockchip RK322x TV Boxes (validated on **BTV E9 / R29 `XT-MX5_V01`** and templated for **A95X R1**, **MXQ 4K**, and **RK3229 XMS6**).

It boots directly from internal **eMMC** (`rkdeveloptool` Maskrom flash — no SD card needed after setup) into a **Dual-Mode Architecture**:
- **AlpineBox Desktop (`E16 + Web Hub :8080`)**: non-root X11 desktop (`su-exec box`, `dbus-run-session`), software-safe browser fallback (`firefox-esr -> chromium -> netsurf-gtk3 -> dillo`), IR mouse/power daemon, Tri-State PWM LED daemon, and local web portal.
- **LinuxTV (`Kodi 21 Omega GBM + V4L2-Request VPU + Mali-400`)**: 10-foot cinema mode with hardware VPU (`rkvdec` / `hantro` / `rockchip-rga`) + seamless CPU fallback, Mali-400 `500 MHz` `simple_ondemand` (`50 ms` polling), `40 MiB` streaming cache, EDID-aware output (`1080p60` on TVs, `720p60` safe ceiling on legacy Blackmagic `BMD HDMI` capture cards), `48 kHz` ALSA HDMI audio, localized UI (`en_gb`, `pt_br`, `es_es`), and Widevine L3 streaming add-on support.

---

## Documentation Map

| Guide | Focus |
| :--- | :--- |
| [**SSOT Architecture & Multi-Board Ecosystem**](docs/architecture-ssot.md) | `boards/*.toml`, `profiles/*.toml`, `sources.toml`, JSON Schemas, runtime rendering, adding new boards |
| [**LinuxTV, Kodi 21 VPU & EDID Display**](docs/linuxtv-kodi-vpu.md) | V4L2-Request + CPU fallback, Mali-400 50 ms tuning, 40 MB cache, OBS vs. TV EDID, 48 kHz audio, i18n `.po`, IR capture |
| [**Hardware Reference: BTV E9 (`XT-MX5_V01`)**](docs/hardware-btv-e9.md) | Protected GPIOs, Tri-State PWM LEDs, U-Boot `2026.04` FIT `fdt-1` cold-boot `NET` LED fix, calibration |
| [**Direct eMMC Flashing & OTA Pipeline**](docs/flashing-and-pipeline.md) | `btv build`, Maskrom `rkdeveloptool` flash, 4 MiB eMMC backup, 7-phase transactional `btv deploy`, CI/CD |
| [**Upstream References Matrix**](docs/UPSTREAM-REFERENCES.md) | Armbian `rk322x-box`, Nura/Alpine, LibreELEC `ilmich`, Kodi repos, SHA-256 verification, licenses |
| **User Guides (i18n)** | [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md) |

---

## Repository Layout

```text
AlpineBox/
├── Cargo.toml                  # Rust workspace (btv-schema + btv-cli)
├── AGENTS.md                   # SSOT rules, hardware pin guardrails, verification gates
├── btv.example.toml            # Annotated user configuration template
├── sources.toml                # Pinned upstream URLs, SHA-256 digests, Kodi/Widevine repos
├── boards/                     # Hardware SSOT definitions (btv-e9-xt-mx5, a95x-r1, mxq-4k, rk3229-xms6) + LED presets
├── profiles/                   # OpenRC & package workload bundles (base-desktop, hub-sala, linuxtv)
├── schemas/                    # Auto-exported JSON Schemas (board, config, profile, sources)
├── assets/                     # Real target scripts, udev VPU rules, init.d scripts, IR keymaps, E16 themes
├── builder/                    # Image builder (`build-image.sh`, `patch-dtb.py` DTB + `--uboot-fdt`, FFmpeg V4L2-Request)
├── crates/
│   ├── btv-schema/             # Strongly typed TOML parser, validator, runtime renderer
│   └── btv-cli/                # Cross-platform CLI (`btv`) + TUI (`ratatui`)
├── docs/                       # English technical guides + i18n user documentation (`pt-BR`, `es`)
└── tests/python/               # Offline unit tests for LinuxTV, LED PWM, IR daemon, Web Hub, and builder
```

---

## Quick Start (Build, Flash Directly to eMMC & Deploy)

1. **Generate & validate local machine config (`btv.toml`, git-ignored):**
   ```sh
   git clone https://github.com/orgchrono/AlpineBox.git
   cd AlpineBox
   cargo run --release -p btv-cli -- init
   cargo run --release -p btv-cli -- validate
   ```
   > [!WARNING]
   > **Change default credentials before deploying on a LAN:** without a local SSH key, `btv.example.toml` defaults to `ssh_password = "1"` and `sudo NOPASSWD` for bench testing. Pass `--ssh-pubkey ~/.ssh/id_ed25519.pub` or run `passwd box` / `passwd root` on the device.

2. **Build a compressed Dual-Mode image & flash straight to internal eMMC:**
   ```sh
   cargo run --release -p btv-cli -- sources check
   cargo run --release -p btv-cli -- build --target fusion --compress
   cargo run --release -p btv-cli -- flash
   ```
   Supported builders: `--runner auto|native|wsl|docker` and `--target fusion|desktop|libreelec`. No SD card is needed: `btv flash` writes directly to eMMC via Rockchip Maskrom USB (`2207:320b` / `rkdeveloptool`, including WSL2 `usbipd-win` guidance on Windows). See [**Flashing & Pipeline**](docs/flashing-and-pipeline.md).

3. **Transactional OTA updates over SSH:**
   ```sh
   cargo run --release -p btv-cli -- discover
   cargo run --release -p btv-cli -- deploy --plan --host <BOX_IP>
   cargo run --release -p btv-cli -- deploy --host <BOX_IP>
   cargo run --release -p btv-cli -- deploy --host <BOX_IP> --skip-packages
   ```
   `btv deploy` works seamlessly even while **LinuxTV (Kodi)** is running: it safely switches to Desktop, applies the staged manifest, runs `Verify Gate`, and restores LinuxTV automatically while keeping all Disney+/Netflix login databases untouched.

---

## Common CLI Commands (`btv`)

```sh
btv                                   # Opens interactive TUI dashboard
btv schema export --out schemas       # Regenerate JSON Schemas from Rust structs
btv test --host <IP> --suite linuxtv  # E2E check: CMA 128M, Mali GPU, JSON-RPC :8085, Widevine, 10 add-ons
btv leds status --host <IP>           # Live Power/Net semantic state & hardware backend
btv leds inspect --host <IP>          # Pruned free GPIO candidates via kernel pinmux + bus guard
btv leds calibrate --host <IP> --apply-board
btv leds preset cinema --host <IP>    # Switch standard | cinema | stealth | night_dim | diagnostic
btv extract-dtb emmc_backup.img       # Pure-Rust DTB extractor (0xd00dfeed) without dtc
btv uart --port COM3                  # Cross-platform serial console (COMx / /dev/ttyUSBx)
```

On the device itself:
- Switch modes at any time: `sudo btv-mode-switch linuxtv` / `sudo btv-mode-switch desktop` (or `btv-mode-switch --default linuxtv`).
- Capture raw IR remote scancodes: `sudo python3 /usr/local/bin/btv-ir-mouse-daemon --capture`.
- Silence cold-boot bright green `NET` LED in U-Boot FIT `fdt-1`: `builder/patch-dtb.py --uboot-fdt` (see [**Hardware Guide**](docs/hardware-btv-e9.md)).
