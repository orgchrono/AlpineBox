# LinuxBox — SSOT Multi-Board Platform & LinuxTV/PCBox OS for ARM TV Boxes

> Language: **English** · [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md)

**LinuxBox** (<https://github.com/orgchrono/LinuxBox>) is a reproducible, zero-hardcode **Single Source of Truth (SSOT)** operating system and cross-platform CLI orchestrator (`Windows`, `Linux`, `macOS`) for Rockchip RK322x / ARM TV Boxes.

### Compatible Devices (`RK3228A / RK3228B / RK3229`)

| Tier | Supported Devices | SSOT Profile / Onboarding |
| :--- | :--- | :--- |
| **Verified** | **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)** | [`boards/btv-e9-xt-mx5.toml`](boards/btv-e9-xt-mx5.toml) |
| **Included Profiles** | **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini** | [`a95x-r1.toml`](boards/a95x-r1.toml) · [`mxq-4k.toml`](boards/mxq-4k.toml) · [`rk3229-xms6.toml`](boards/rk3229-xms6.toml) |
| **Community Bring-Up** | **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28** | [`docs/COMPATIBLE-DEVICES.md`](docs/COMPATIBLE-DEVICES.md) via `linuxbox board probe` |

It boots directly from internal **eMMC** via USB Maskrom (`rkdeveloptool` — zero SD card required after initial flash) using a **3-layer rootfs pipeline** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`) declared across **5 canonical SSOT editions**:

| Edition (`editions/*.toml`) | Default Mode | Rootfs Layers | Est. RAM | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| **`fusion`** *(Default)* | `linuxtv` | `minirootfs`, `core-rootfs`, `tv-rootfs`, `pc-rootfs` | ~310 MB | Flagship dual-mode: boots directly into **LinuxTV** and switches to **PCBox** on demand (~3s) |
| **`tv`** | `linuxtv` | `minirootfs`, `core-rootfs`, `tv-rootfs` | ~285 MB | Dedicated 10-foot **LinuxTV** appliance (`kodi-gbm` + VPU + Web Hub + Accounts), zero X11/E16 |
| **`pcbox`** *(alias `desktop`)* | `pcbox` | `minirootfs`, `core-rootfs`, `pc-rootfs` | ~210 MB | Lightweight **PCBox** workstation (E16 + Tint2 + Browser + Web Hub), zero Kodi |
| **`core`** | `headless` | `minirootfs`, `core-rootfs` | ~75 MB | Ultra-lean headless OpenRC appliance (`<80 MiB` RAM) for NAS, IoT, Print/AirPlay, or servers |
| **`libreelec`** | `libreelec` | `libreelec` | ~300 MB | Upstream LibreELEC RK322x image patched with board DTB, IR keymap, and `led-ctl` |

In **`LinuxBox Fusion`**, **LinuxTV (`Kodi 21 Omega GBM + V4L2-Request VPU + Mali-400`)** is the primary foreground session (`DEFAULT LinuxTV_Kodi`), and **PCBox (`E16 + Web Hub :8080`)** opens on demand via the Kodi Home bar (`Open PCBox`), Kodi Power menu (`PCBox (Desktop)`), Web Hub (`http://box.local:8080`), IR button (`BTN_MOUSE` / `KEY_F6`), or `sudo mode-switch pcbox`. Pressing `KEY_TV` / `KEY_VIDEO` or running `sudo mode-switch linuxtv` switches straight back to LinuxTV.

---

## Documentation Map

| Guide | Focus |
| :--- | :--- |
| [**Project Blueprint & Architecture Deep Dive**](docs/ABOUT.md) | Why Armbian + Alpine `minirootfs` + BusyBox/OpenRC + LibreELEC VPU + Rust SSOT, ARM hardware interfaces, and 1 GiB RAM optimization |
| [**SSOT Architecture & Multi-Board Ecosystem**](docs/architecture-ssot.md) | `boards/*.toml`, `editions/*.toml`, `remotes/*.toml`, `profiles/*.toml`, `sources.toml`, 6 JSON Schemas, runtime rendering |
| [**LinuxTV, Kodi 21 VPU & EDID Display**](docs/linuxtv-kodi-vpu.md) | V4L2-Request + CPU fallback, Mali-400 `50 ms`, `40 MiB` cache, `1080p60` TV vs `720p60` OBS, `48 kHz` audio, `skin.linuxbox`, 3-track Accounts & QR |
| [**Hardware Reference: BTV E9 (`XT-MX5_V01`)**](docs/hardware-btv-e9.md) | Protected GPIOs, Tri-State PWM LEDs (`led-ctl`), U-Boot `2026.04` FIT `fdt-1` cold-boot `NET` LED fix, optical calibration |
| [**Direct eMMC Flashing & OTA Pipeline**](docs/flashing-and-pipeline.md) | `linuxbox build`, 3-layer rootfs cache, Maskrom `rkdeveloptool`, 4 MiB eMMC backup, transactional `linuxbox deploy`, CI/CD |
| [**Upstream References Matrix**](docs/UPSTREAM-REFERENCES.md) | Armbian `rk322x-box`, Nura/Alpine, LibreELEC `ilmich`, Kodi repos, SHA-256 verification, licenses |
| [**Contributing Guide**](CONTRIBUTING.md) & [**Roadmap**](docs/ROADMAP.md) | Adding boards (`linuxbox board probe`), mapping IR (`linuxbox ir capture`), agent skills, upcoming milestones |
| **User Guides (i18n)** | [Português (Brasil)](docs/i18n/pt-BR/README.md) · [Español](docs/i18n/es/README.md) |

---

## Repository Layout

```text
LinuxBox/
├── Cargo.toml                  # Rust workspace (linuxbox-schema + linuxbox-cli)
├── AGENTS.md                   # SSOT operational rules, pin guardrails, verification gates
├── CONTRIBUTING.md             # Board/remote onboarding, schema hygiene, PR checks
├── linuxbox.example.toml       # Annotated user configuration template (git-ignored linuxbox.toml via init)
├── sources.toml                # Pinned upstream URLs, [armbian], [rootfs], SHA-256 digests, Kodi/Widevine repos
├── boards/                     # Hardware SSOT specs (btv-e9-xt-mx5, a95x-r1, mxq-4k, rk3229-xms6) + LED presets
├── editions/                   # OS editions (fusion, tv, pcbox, core, libreelec)
├── remotes/                    # IR definitions with dual-mode [actions.linuxtv] & [actions.pcbox]
├── profiles/                   # OpenRC & package bundles (base-desktop, hub-sala, linuxtv, nas-cloud, etc.)
├── schemas/                    # Auto-exported JSON Schemas (board, config, edition, profile, remote, sources)
├── assets/                     # Unprefixed target daemons/scripts, udev VPU rules, init.d scripts, keymaps, themes
├── builder/                    # 3-layer image builder (`build-image.sh`, `patch-dtb.py`, FFmpeg V4L2-Request, `check-image.sh`)
├── crates/
│   ├── linuxbox-schema/        # Strongly typed TOML parser, validator, runtime renderer
│   └── linuxbox-cli/           # Cross-platform CLI (`linuxbox`) + TUI (`ratatui`)
├── docs/                       # Blueprint (`ABOUT.md`), Roadmap (`ROADMAP.md`), English specs + i18n (`pt-BR`, `es`)
├── .agents/skills/             # AI coding agent workflows (deploy, board bring-up, LED optical calib, flash, QA, accounts)
└── tests/python/               # Offline unit tests for LinuxTV, Account Hub, LED PWM, IR daemon, Web Hub, and builder
```

---

## Quick Start (Build, Flash Directly to eMMC & Deploy)

1. **Generate & validate local machine config (`linuxbox.toml`, git-ignored):**
   ```sh
   cargo run --release -p linuxbox-cli -- init --edition fusion --board btv-e9-xt-mx5
   cargo run --release -p linuxbox-cli -- validate
   ```
   > [!WARNING]
   > **Change default credentials before deploying on a LAN:** without a local SSH key, `linuxbox.example.toml` defaults to `ssh_password = "1"` and `sudo NOPASSWD` for bench testing. Pass `--ssh-pubkey ~/.ssh/id_ed25519.pub` or run `passwd box` / `passwd root` on the device.

2. **Build a compressed Fusion image & flash straight to internal eMMC:**
   ```sh
   cargo run --release -p linuxbox-cli -- sources check
   cargo run --release -p linuxbox-cli -- build --target fusion --compress
   cargo run --release -p linuxbox-cli -- flash
   ```
   Supported builders: `--runner auto|native|wsl|docker` and `--target fusion|tv|pcbox|core|libreelec|armbian` (`--rootfs-cache` reuses the intermediate `core-rootfs` layer; `--uboot-fdt` patches U-Boot cold-boot EPHY LEDs). On Windows, `linuxbox flash` drives WSL2 + `usbipd-win` + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`, Rockchip Maskrom `2207:320b`). See [**Flashing & Pipeline**](docs/flashing-and-pipeline.md).

3. **Transactional OTA updates over SSH:**
   ```sh
   cargo run --release -p linuxbox-cli -- discover
   cargo run --release -p linuxbox-cli -- deploy --plan --host <BOX_IP>
   cargo run --release -p linuxbox-cli -- deploy --host <BOX_IP> --skip-packages --suite linuxtv
   ```
   `linuxbox deploy` works seamlessly even while **LinuxTV (Kodi)** is active: it saves a snapshot backup, switches safely if needed, renders `/etc/linuxbox/*`, syncs assets & OpenRC `deptree`, runs `Verify Gate`, and restores LinuxTV while preserving all Disney+, Netflix, and YouTube login databases.

---

## Common CLI Commands (`linuxbox`)

```sh
linuxbox                                     # Opens interactive TUI dashboard
linuxbox schema export --out schemas         # Regenerate all 6 JSON Schemas from Rust structs
linuxbox validate                            # Validate board + edition + profiles + remote + sources
linuxbox board list                          # List supported SSOT boards and pin counts
linuxbox board probe --host <IP> --out boards/new.toml
linuxbox ir map                              # Show dual-mode LinuxTV vs PCBox remote table
linuxbox ir capture --host <IP> --out remotes/custom.toml
linuxbox ir test --host <IP>                 # Audit live ir-mouse-daemon, keymaps, /dev/input/event*
linuxbox screen --mode kodi --host <IP> --out .linuxbox/kodi.png
linuxbox test --host <IP> --suite linuxtv    # E2E check: CMA 128M, Mali-400, JSON-RPC :8085, Widevine, IR, extlinux
linuxbox leds status --host <IP>             # Live Power/Net semantic state & hardware backend
linuxbox leds inspect --host <IP>            # Pruned free GPIO candidates via pinmux + bus guard
linuxbox leds calibrate --host <IP> --camera http://<CAM>/shot.jpg --apply-board
linuxbox leds preset cinema --host <IP>      # standard | cinema | stealth | night_dim | diagnostic
linuxbox extract-dtb emmc_backup.img         # Pure-Rust DTB extractor (0xd00dfeed) without dtc
linuxbox uart --port COM3                    # Cross-platform serial console (COMx / /dev/ttyUSBx)
```

On the device itself:
- Switch modes at any time: `sudo mode-switch pcbox` / `sudo mode-switch linuxtv` (or `sudo mode-switch --default linuxtv`).
- Capture raw IR remote scancodes locally: `sudo python3 /usr/local/bin/ir-mouse-daemon --capture`.
- Silence cold-boot bright green `NET` LED in U-Boot FIT `fdt-1`: `builder/patch-dtb.py --uboot-fdt` (see [**Hardware Guide**](docs/hardware-btv-e9.md)).
