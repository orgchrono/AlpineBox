# Direct eMMC Flashing, Image Build & OTA Deployment Pipeline

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

AlpineBox targets **direct eMMC installation** (no external microSD required after initial Maskrom flash), followed by fast, transactional **OTA SSH deployments**.

---

## 1. Building Images From Scratch (`btv build`)

The Linux image builder ([`builder/build-image.sh`](../builder/build-image.sh)) runs natively on Linux, inside **WSL2**, or via **Docker**:

```sh
cargo run --release -p btv-cli -- sources check
cargo run --release -p btv-cli -- build --target fusion --compress
```

### Supported Targets
- `--target fusion` *(default)*: Dual-Mode eMMC image combining **Armbian U-Boot/kernel (`current-rockchip 6.18.x`)**, **Nura / Alpine armv7 OpenRC rootfs**, **Desktop E16 + Web Hub**, and **LinuxTV (Kodi 21 Omega GBM + FFmpeg V4L2-Request)** selectable at boot (`extlinux.conf`) or dynamically in ~3s (`btv-mode-switch`).
- `--target desktop`: Pure AlpineBox Desktop (E16 + browser fallback + Web Hub) without Kodi/LinuxTV packages.
- `--target libreelec`: Dedicated LibreELEC RK322x image (`[images.libreelec]`) patched with AlpineBox board DTB, IR keymap, and LED controller.

During build, `builder/patch-dtb.py` enables HDMI, GPU Mali-400, IR, MMC, SARADC, sets `cma=128M`, and configures boot-silent LEDs (`default-state = "off"`). [`builder/check-image.sh`](../builder/check-image.sh) verifies DTB nodes and partition integrity before emitting `.img` / `.img.xz` + `.sha256` into `.btv/out/`.

---

## 2. Flashing Directly to eMMC via USB Maskrom (`btv flash`)

No microSD card is needed — write `.btv/out/alpinebox-rockchip-rk322x.img` directly to internal eMMC using Rockchip USB Maskrom (`VID 2207 / PID 320b`) and `rkdeveloptool`:

### Linux Host
1. Connect a USB-A to USB-A cable to the TV Box OTG port while holding the physical recovery button (`gpiochip3:25`, usually inside the AV jack) as power is applied (or trigger `--enter-usb-loader` / 5-second hold via running AlpineBox).
2. Flash straight to LBA `0x0`:
   ```sh
   cargo run --release -p btv-cli -- flash
   # Equivalent manual sequence:
   # sudo rkdeveloptool db .btv/cache/rk322x_miniloader_at_v2.56.bin
   # sudo rkdeveloptool wl 0x0 .btv/out/alpinebox-rockchip-rk322x.img
   # sudo rkdeveloptool rd
   ```
3. Unplug the USB-A OTG cable before connecting to your TV or HDMI capture card.

### Windows Host (via WSL2 + `usbipd-win`)
1. Attach Rockchip USB (`2207:320b`) from an elevated PowerShell prompt:
   ```powershell
   usbipd list
   usbipd bind --busid <BUSID>
   usbipd attach --wsl --busid <BUSID>
   ```
2. Install `rkdeveloptool` in WSL Ubuntu and run:
   ```powershell
   cargo run --release -p btv-cli -- flash
   ```
   *(Alternatively, use Windows `RKDevTool` / `upgrade_tool` pointing at `.btv\out\alpinebox-rockchip-rk322x.img`.)*

---

## 3. Bootloader eMMC Layout & Cold-Boot Backup (`btv-e9-xt-mx5`)

From `boards/btv-e9-xt-mx5.toml` (`[storage]`):
- `sector_bytes = 512`
- `idbloader`: LBA `64`
- `u-boot FIT`: LBA `16384` (byte offset `0x40000` FIT header; `fdt-1` at `0x184200` on Armbian `2026.04`)
- `trust`: LBA `24576`
- `boot / root partition`: LBA `32768` (`mmcblk2p1` starts `>= 8192` / `4 MiB`)

Always capture a verified 4 MiB backup before touching eMMC U-Boot FIT:
```sh
sudo mkdir -p /var/backups/btv
sudo dd if=/dev/mmcblk2 of=/var/backups/btv/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
sha256sum /var/backups/btv/emmc_bootloader_4mb_orig.img
```

---

## 4. Transactional 7-Phase OTA Pipeline (`btv deploy`)

Once the box is reachable over Ethernet/Wi-Fi, all configuration and script updates ship over a single SSH session via `btv deploy`:

```text
1. Preflight SSOT & SSH  ─► Validates btv.toml + board + profiles + sources & probes SSH
2. Stage & Manifest      ─► Renders /etc/btv/*, leds-overlay.dts, build-plan.json + SHA-256 manifest
3. Plan & Diff vs Box    ─► Compares staged SHA-256 map against remote manifest (--plan stops here)
4. Lock & Snapshot       ─► Saves rollback archive on the box before touching runtime files
5. Apply OTA Bundle      ─► Uploads changed assets, syncs apk/OpenRC deptree, rebuilds DTB if needed
6. Verify Gate           ─► Runs `btv test` E2E suite; triggers automatic rollback on failure
7. Commit State          ─► Records final manifest SHA-256 and restores LinuxTV if it was active
```

Useful variants:
- `btv deploy --plan --host <BOX_IP>`: dry-run diff showing exact file changes.
- `btv deploy --host <BOX_IP> --skip-packages`: ~3-second OTA update when only scripts/configs changed.
- `btv test --host <BOX_IP> --suite linuxtv`: verifies CMA (`128M`), Mali-400 governor, JSON-RPC `:8085`, Widevine shim, and streaming add-ons.

---

## 5. CI/CD & Release Automation

- [`.github/workflows/ci.yml`](../.github/workflows/ci.yml): validates `btv validate`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `schemas/*.schema.json` freshness, offline Python unit tests (`tests/python/`), POSIX shell syntax (`bash -n`), and pure LF checks.
- [`.github/workflows/release.yml`](../.github/workflows/release.yml): cross-compiles and publishes signed `btv` binaries (`linux-x86_64`, `windows-x86_64.exe`, `macos-aarch64`) on `v*` tags.
