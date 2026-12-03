# Compatible Devices & Supported Hardware Matrix

> Language: **English** · [README](../README.md) · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [SSOT Architecture](architecture-ssot.md)

**LinuxBox** targets ARMv7 TV Boxes built around **Rockchip RK3228A / RK3228B / RK3229** SoCs (quad-core Cortex-A7, Mali-400 MP2 GPU with Lima, stateless `rkvdec`/`hantro` VPU, internal eMMC or microSD boot), using declarative board profiles under [`boards/`](../boards/).

---

## Tier 1 — Hardware-Verified Reference Boards

| Model / Variant | SSOT Profile | SoC | RAM / Flash | Wi-Fi / BT | Hardware Verification Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **BTV E9 / BTV E9+ / R29 (`XT-MX5_V01`)** | [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml) | RK3229 | 1024 MB DDR3 / 8 GB eMMC | `ssv6051p` | **Fully verified on live hardware:** Mali-400 GBM, V4L2-Request, CMA `128M`, 48 kHz ALSA HDMI (`1080p60` TV & `720p60` Blackmagic OBS), Tri-State 100 Hz PWM LEDs (`3:21`+`0:1` & `2:8`+`2:14`), NEC IR (`btv-e9-nec`), U-Boot FIT silent-NET patch. |

---

## Tier 2 — SSOT Board Profiles Shipped in Repository

Ready-to-deploy SSOT templates modeled from upstream DTS overlays (`rk322x-led-conf*`); validate GPIO/LED mapping on your unit via `linuxbox leds inspect` / `linuxbox leds calibrate` and `linuxbox ir capture`:

| Model / Variant | SSOT Profile | SoC | Target DTBs / Notes |
| :--- | :--- | :--- | :--- |
| **A95X R1 / Nexbox** | [`boards/a95x-r1.toml`](../boards/a95x-r1.toml) | RK3229 | `led-conf4`, eMMC overlay |
| **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)** | [`boards/mxq-4k.toml`](../boards/mxq-4k.toml) | RK3229 | `led-conf2`, classic `R329Q` RK3229 family |
| **XMS6 / H96 Mini / Generic RK3229** | [`boards/rk3229-xms6.toml`](../boards/rk3229-xms6.toml) | RK3229 | `led-conf1`, fallback DTB donor |

---

## Tier 3 — Compatible RK3228A / RK3228B / RK3229 Family (Community Bring-Up)

Because LinuxBox boots on Armbian `rk322x-box` U-Boot + Linux `6.18.x` kernel/overlays, any RK3228A, RK3228B, or RK3229 TV Box supported by Armbian `rk322x-box` can be onboarded without touching core OS scripts:

| Common Retail Boxes / Mainboards | SoC Family | Bring-Up Flow |
| :--- | :--- | :--- |
| **MXQ Pro 4K** (`R329Q_V2.0` / `V3.1`) · **Scishion V88 / V88 Piano / V88 Pro** | RK3229 / RK3228B | `linuxbox board probe --host <IP> --out boards/<id>.toml` |
| **H96 Mini RK3229** · **X96 Mini (RK3229 clones)** · **TX2 / TX2-R2** | RK3229 / RK3228 | `linuxbox board probe` + `linuxbox ir capture` |
| **T95D / T95Z / T95K (RK3229 variants)** · **Mini M8S (RK3229)** | RK3229 | `linuxbox board probe` + `linuxbox leds calibrate` |
| **Beelink X2** · **MK809V** · **Q+ / Q-Box (RK3229)** · **Sunvell R69** | RK3228 / RK3229 | Select matching `led_profile_name` (`led-conf1..7`) |
| **XT-MX4N / R28 / R29 PCB revisions** | RK3229 | Similar to `btv-e9-xt-mx5`; confirm protected GPIOs first |

### Minimum Hardware Requirements & Notes
- **SoC**: Rockchip RK3228A, RK3228B, or RK3229 (ARMv7 Cortex-A7 + Mali-400). Boxes sold under the same shell name (e.g., MXQ Pro 4K, X96 Mini) often ship with Amlogic `S905W`/`S905X` or Allwinner `H3`/`H6`/`H313` instead — inspect PCB markings or `/proc/device-tree/compatible` (`rockchip,rk3229` / `rockchip,rk3228`) before flashing to eMMC.
- **Memory & Storage**: `1024 MB`+ RAM (`384 MB` zram + `cma=128M` tuned out of the box), `4 GB`–`16 GB` internal eMMC (or microSD). Boxes using raw NAND flash without eMMC controller support require microSD boot (`[storage].kind = "sd"`).
- **USB Maskrom Flash**: OTG USB-A port + reset switch (typically inside the AV jack) exposing Rockchip VID `2207` / PID `320b` for `linuxbox flash`.

---

## Bring-Up Workflow for a New Device

1. Capture real device-tree, storage, ALSA, input, and protected-GPIO metadata via SSH:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<new-board>.toml
   ```
2. Capture your physical remote's NEC scancodes and configure dual-mode `linuxtv` / `pcbox` bindings:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --out remotes/<new-remote>.toml
   ```
3. Run safe electrical + camera LED discovery (`leds inspect` -> `leds electrical-probe` -> `leds calibrate --camera`).
4. Validate and contribute your TOML files ([`CONTRIBUTING.md`](../CONTRIBUTING.md)).
