# Hardware Reference: BTV E9 / R29 (`XT-MX5_V01` — Rockchip RK3229)

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

Hardware reference derived from live inspection of the `XT-MX5_V01` mainboard (`Linux current-rockchip armv7l`), `/boot/dtb/overlay/rk322x-led-conf7.dtbo`, Armbian U-Boot `2026.04` FIT `fdt-1`, and optical camera calibration across all safe GPIOs.

---

## 1. Protected GPIOs (`[[protected_gpios]]`)

These pins **must never** be driven by LED probing or calibration:

| Chip / Line | RK Pin | Kernel Consumer / Function | Reason |
| :--- | :--- | :--- | :--- |
| `gpiochip1:3` | `GPIO1_A3` | `spk-en` | Audio amplifier enable |
| `gpiochip1:11` | `GPIO1_B3` | `110b0030.rockchip-ir-receiver` | NEC Infrared receiver |
| `gpiochip1:17` | `GPIO1_C1` | `cd` (`30000000.mmc`) | microSD card-detect |
| `gpiochip2:11` | `GPIO2_B3` | `vdd-hdmi-phy-regulator` (`led-conf7`) | HDMI PHY power rail (`active_low`) |
| `gpiochip2:26` | `GPIO2_D2` | `reset` (SDIO / Wi-Fi) | Wi-Fi controller (`ssv6051p`) reset |
| `gpiochip3:20` | `GPIO3_C4` | `vcc-host-regulator` | 5V USB Host rail |
| `gpiochip3:22` | `GPIO3_C6` | `vcc-otg-regulator` | 5V USB OTG rail |
| `gpiochip3:25` | `GPIO3_D1` | `reset-key` | Physical Reset / Maskrom button |

Additionally, `btv-led-ctl` blocks all `RK322X_CRITICAL_BUS_PINS` (`gpiochip1:16..31` SDMMC/eMMC, `gpiochip2:7` eMMC, `gpiochip1:10..11` UART2, `gpiochip2:0..6` input-only NAND/eMMC-adjacent pads) and automatically prunes any pin with `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins`.

---

## 2. Tri-State + 100 Hz PWM LED Architecture (`power` / `net` / `all`)

On the **XT-MX5_V01** PCB, exactly **4 GPIO lines** control the dual front acrylic windows:
- **`gpiochip3:21`** (`GPIO3_C5`): `POWER` green channel (`35%` PWM cap avoids green acrylic bleed into the adjacent `NET`/`IR` windows).
- **`gpiochip0:1`** (`GPIO0_A1`, internal pull-up): `POWER` red channel (`low` = off, `hiz` = ~2% leakage, `high@18` = readable standby `red_weak`, `high` = full red).
- **`gpiochip2:8`** (`GPIO2_B0`, 8 mA drive): `NET` green channel (`25%` PWM matches `POWER` 35% @ 4 mA perceptual brightness).
- **`gpiochip2:14`** (`GPIO2_B6`, 8 mA drive): `NET` red channel (`high` on link down; mixes with `gpiochip2:8` for lime/orange).

Full SSOT truth table ([`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml)):

| Window (`group`) | State (`name`) | Visual Color | `3:21` | `0:1` | `2:8` | `2:14` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `power` | `green` | Pure green | `high@35` | `low` | - | - |
| `power` | `lime` | Vivid lime (LinuxTV / Busy) | `high@35` | `high` | - | - |
| `power` | `orange` | Orange (Thermal / Error warning) | `high@12` | `high` | - | - |
| `power` | `red_weak` | Dim readable red (Standby) | `low` | `high@18` | - | - |
| `power` | `red_strong` | Strong red (Shutdown) | `low` | `high` | - | - |
| `power` | `power_off` | Power off | `low` | `low` | - | - |
| `net` | `net_green` | Net pure green (Ethernet up) | - | - | `high@25` | `low` |
| `net` | `net_lime` | Net lime (Wi-Fi up) | - | - | `high@18` | `high@55` |
| `net` | `net_orange` | Net orange (Degraded / no IPv4) | - | - | `high@4` | `high@60` |
| `net` | `net_red_weak` | Net dim red | - | - | `low` | `high@14` |
| `net` | `net_red_strong` | Net strong red (No carrier) | - | - | `low` | `high` |
| `net` | `net_off` | Net off | - | - | `low` | `low` |
| `all` | `off` | **All off** | `low` | `low` | `low` | `low` |

---

## 3. Solving the Bright Green `NET` LED on Cold Boot (U-Boot FIT + Kernel DTB)

### Root Cause
Even when the Linux DTB (`/boot/rk322x-box-btv.dtb`) and OpenRC (`btv-leds-early`) set all LEDs off, the **bright green `NET` LED (`gpiochip2:8` + `gpiochip2:14`) turns on full strength immediately at power-on (~0–5 s)** before Linux mounts or binds drivers.

Hardware inspection of raw eMMC (`/dev/mmcblk2`) revealed why:
- Armbian's **U-Boot `2026.04` FIT image** at offset `0x40000` (1536-byte FIT header) embeds `fdt-1` at offset `0x184200` (`data-size = 0x8760` = `34656` bytes, unsigned — zero cryptographic hashes).
- Inside `fdt-1`:
  - `/pinctrl/gmac/phy-pins` configures `<0x02 0x0e 0x02 0x4b 0x02 0x08 0x02 0x4b>` (`MUX 2` = hardware EPHY LED function driving `gpiochip2:8` and `gpiochip2:14` directly!).
  - `/ethernet@30200000` uses `pinctrl-0 = <&phy_pins>` (`status = "okay"`).
  - `/leds/main` (`gpiochip3:21`) has `default-state = "on"`.

### Safe Surgical Fix (`builder/patch-dtb.py --uboot-fdt`)
Linux loads its own `/boot/rk322x-box-btv.dtb` via `/extlinux/extlinux.conf`, so disabling `ethernet@30200000` and muxing `phy-pins` in U-Boot's **boot-time `fdt-1` only** silences the EPHY LED on cold boot **without affecting Linux Ethernet (`eth0`)**.

`patch_uboot_fit_leds_dts()` in [`builder/patch-dtb.py`](../builder/patch-dtb.py) applies 4 idempotent changes to `fdt-1`:
1. Rewrites `/pinctrl/gmac/phy-pins` (`rockchip,pins`): changes `gpiochip2:14` and `gpiochip2:8` mux from `0x02` (`EPHY`) to `0x00` (`GPIO`) with `pcfg-pull-down` phandle.
2. Sets `ethernet@30200000` `status = "disabled"` inside U-Boot `fdt-1` only.
3. Attaches `pinctrl-names = "default"; pinctrl-0 = <&phy_pins>;` to `/leds` so U-Boot applies pull-down immediately when probing `gpio-leds`.
4. Sets `default-state = "off"` on `/leds/main` and injects `power-standby`, `net-link`, and `net-err` with `default-state = "off"`.

### Mandatory Backup & Recovery Protocol Before Writing `/dev/mmcblk2`
1. Back up the first 4 MiB of eMMC on both the box and workstation:
   ```sh
   sudo mkdir -p /var/backups/btv
   sudo dd if=/dev/mmcblk2 of=/var/backups/btv/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
   sha256sum /var/backups/btv/emmc_bootloader_4mb_orig.img
   ```
2. Verify `fdt1_new.dtb` compiles cleanly with `dtc`, stays well within headroom (`<= 65536` bytes), and the updated 1536-byte FIT header matches exact header size (`== 1536` bytes) **before** writing `seek=$((0x40000))` and `seek=$((0x184200))` (`conv=fsync`).
3. Restore instantaneously if ever needed:
   ```sh
   sudo dd if=/var/backups/btv/emmc_bootloader_4mb_orig.img of=/dev/mmcblk2 bs=1M count=4 conv=fsync
   ```

---

## 4. Semantic State Machine & Presets

| Window | Role (`[led_semantics]`) | Default State | Meaning |
| :--- | :--- | :--- | :--- |
| `power` | `booting` | `blink:green` | Booting (while `NET` stays off) |
| `power` | `online` | `green` (`lime` in LinuxTV) | Desktop ready (`green`) or LinuxTV Kodi (`lime`) |
| `power` | `busy` | `lime` | OTA update / critical task |
| `power` | `warning` | `orange` | Thermal alert (`>= 88°C`, clears `<= 82°C`) or `--warning` |
| `power` | `standby` | `red_weak` | Soft-standby via IR Power |
| `power` | `shutdown` | `red_strong` | Shutdown / poweroff sequence |
| `all` | `night` | `off` | All windows off |
| `net` | `net_eth_idle` / `net_eth_txrx` | `net_green` / `blink:net_green` | Ethernet link + IPv4 + default route |
| `net` | `net_wifi_idle` / `net_wifi_txrx` | `net_lime` / `blink:net_lime` | Wi-Fi link + IPv4 + default route |
| `net` | `net_degraded` | `net_orange` | Carrier up without IPv4 or default route |
| `net` | `net_down` | `net_red_strong` | Disconnected (no carrier) |
| `net` | `net_off` | `net_off` | Net window forced off |

Presets in [`boards/presets/led-behaviors.toml`](../boards/presets/led-behaviors.toml): `standard`, `cinema`, `stealth`, `night_dim`, `diagnostic` (`btv leds preset <name>`).

---

## 5. Diagnostic & Optical Calibration Commands

```sh
btv leds inspect --host <BOX_IP>          # List genuinely free GPIOs after pinmux + bus pruning
btv leds electrical-probe --host <BOX_IP> # Non-destructive HIGH/LOW -> Hi-Z load scoring
btv leds calibrate --host <BOX_IP> --apply-board
btv leds calibrate --host <BOX_IP> --window net --camera http://<PHONE_IP>:8080/shot.jpg --apply-board
btv leds test-cycle --host <BOX_IP> --delay 1.5 --group all
```
