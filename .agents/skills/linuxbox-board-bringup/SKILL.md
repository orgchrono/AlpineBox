---
name: linuxbox-board-bringup
description: >-
  Guides bringing up a new TV Box or SBC in LinuxBox SSOT: optional pre-flash ADB extraction from a
  stock Android box, non-destructive SSH hardware probing (linuxbox board probe), safe GPIO pruning,
  optical LED calibration, NEC IR remote scancode capture, and SSOT validation before adding
  boards/<id>.toml and remotes/<id>.toml.
---

# Multi-ARM Board Bring-Up, Developer Mode and IR Mapping

Use when porting a new **ARMv7 / ARM64** box (Rockchip RK322x/RK33xx/RK35xx, Allwinner H3/H6/H616/H618, Amlogic S905*, Broadcom) with **zero hardcode**.

## Step 0 (optional) - Pre-flash discovery over ADB (stock Android)
Read-only only; never `adb shell` write commands or `fastboot` flashing here.
```sh
adb devices
adb shell getprop ro.product.model
adb shell cat /proc/device-tree/compatible
adb shell cat /proc/cpuinfo
adb shell ls /dev/lirc* /dev/input
adb pull /sys/firmware/fdt ./stock.dtb
```
Feed `stock.dtb` to `linuxbox extract-dtb` and use the model/compatible strings for `board match`.

## Step 1 - Auto-match and scaffold over SSH
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml board list
cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<board-id>.toml
```
When `/usr/local/bin/hw-probe` is installed, probe/match use the full intra-box scan (DT `compatible`, SoC/arch, RAM, storage, MAC OUI, SDIO Wi-Fi VID:PID, GPU/VPU V4L2, `/dev/lirc*`, `led-ctl --inspect-json` protected GPIOs).

## Step 2 - Tune `boards/<board-id>.toml`
1. Review `id`, `name`, `soc`, `arch` (`armv7`/`aarch64`/`x86_64`/`riscv64`), `ram_mb`, `mac_oui`, `dtb_hints`, `[storage]`, `[boot]` (`dtb`, `fallback_dtb`, `cma_mb`, `hdmi_mode`, `xorg_driver`, `kernel_modules`), `[wifi]`, `[memory]`, `[performance]` (`irq_balance_mode`, `irq_rules`), `[ir]` (`driver_modules`), `[audio]`.
2. Never remove entries from `[[protected_gpios]]` (SDMMC, eMMC, UART, IR receiver, Wi-Fi reset, USB/HDMI regulators, audio amp).

## Step 3 - Developer Mode and dynamic IR mapping
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml dev status --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml dev enable --host <BOX_IP> --kodi-osd
cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --duration 30 --remote-id <remote-id> --out remotes/<remote-id>.toml
cargo run -p linuxbox-cli -- --config linuxbox.toml dev export-remote --host <BOX_IP> --remote-id <remote-id> --out remotes/<remote-id>.toml
```
- The IR daemon reads `/dev/lirc0`, blocks protected navigation keys (`UP/DOWN/LEFT/RIGHT/ENTER/OK/BACK/BACKSPACE/ESC`), enforces 1-to-1 assignment, and reloads `/etc/linuxbox/ir-overrides.json` without restart.
- **Never map a mode-switch button to `BTN_MOUSE`**; use `KEY_F6` or another neutral key (see `AGENTS.md`).
- Reference `remote = "<remote-id>"` and `keymap = "<remote-id>.toml"` in the board file, then `ir map --remote <remote-id>`.

## Step 4 - LEDs and SSOT validation
1. Calibrate LEDs with `linuxbox-led-optical-calibration`.
2. Validate before building or deploying:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.example.toml validate
   cargo test -p linuxbox-schema
   ```
