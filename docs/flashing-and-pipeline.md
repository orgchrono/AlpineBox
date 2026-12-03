# Direct eMMC Flashing, 3-Layer Build & OTA Pipeline

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md) · [Blueprint](ABOUT.md)

**LinuxBox** targets **direct eMMC installation** (zero external microSD required after initial Maskrom flash), paired with cached 3-layer image assembly and fast transactional **OTA SSH deployments**.

---

## 1. Building Images With the 3-Layer Rootfs Pipeline (`linuxbox build`)

The image builder ([`builder/build-image.sh`](../builder/build-image.sh)) runs natively on Linux, inside **WSL2**, or via **Docker**:

```sh
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target fusion --compress
```

### 3-Layer Rootfs Assembly & Targets (`editions/*.toml`)
[`builder/build-image.sh`](../builder/build-image.sh) constructs composable Alpine `armv7` (`[rootfs]` in `sources.toml`) layers inside `--rootfs-cache` (`core-rootfs-<branch>.tar.gz`), stripping bloat daemons (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`):

1. **Layer 1 (`minirootfs`)**: verified upstream `alpine-minirootfs` tarball (`edge` `main`/`community`/`testing`).
2. **Layer 2 (`core-rootfs`)**: OpenRC (`box-performance`, `ir-remote`, `boot-ready`), SSH, `networkmanager`, `chronyd`, `/usr/local/bin/led-ctl`, `zram`, `autologin`, and hardware rules (`target = core`, ~75 MB est. RAM).
3. **Layer 3 (`tv-rootfs` / `pc-rootfs` / `fusion`)**:
   - `--target fusion` *(default)*: installs both **`tv-rootfs`** (`kodi-gbm`, V4L2-Request FFmpeg, `linuxtv-setup`/`linuxtv-init`) and **`pc-rootfs`** (`xorg-server`, `e16`, `tint2`, browser, `web-hub`), defaulting boot (`/extlinux/extlinux.conf`: `DEFAULT LinuxTV_Kodi`) and runtime (`/etc/linuxbox/default-mode = linuxtv`) to **LinuxTV**, with `LABEL PCBox_Desktop` (`linuxbox.mode=pcbox`) and ~3s runtime switching via `mode-switch`.
   - `--target tv`: LinuxTV appliance only (`minirootfs` + `core-rootfs` + `tv-rootfs`, ~285 MB est. RAM).
   - `--target pcbox` *(alias `desktop`)*: PCBox workstation only (`minirootfs` + `core-rootfs` + `pc-rootfs`, ~210 MB est. RAM).
   - `--target core`: minimal headless core (~75 MB est. RAM).
   - `--target libreelec` / `--target armbian`: upstream base images patched with LinuxBox DTB, IR keymap, and `led-ctl`.

Pass `--uboot-fdt` to patch U-Boot FIT `fdt-1` directly in the built `.img` so the cold-boot `NET` LED stays silent from second 0. [`builder/check-image.sh`](../builder/check-image.sh) verifies `default-mode`, `ir-actions.json`, `autologin`, `box-performance`, `/extlinux/extlinux.conf`, and zero legacy `btv-*` files before emitting `linuxbox-<target>-<board>.img` (`.xz` + `.sha256`) into `.linuxbox/out/`.

---

## 2. Flashing Directly to eMMC via USB Maskrom (`linuxbox flash`)

Write `.linuxbox/out/linuxbox-fusion-<board>.img` straight to internal eMMC using Rockchip USB Maskrom (`VID 2207 / PID 320b`) and `rkdeveloptool`:

### Linux Host
1. Connect a USB-A to USB-A cable to the TV Box OTG port while holding Reset/Maskrom (`gpiochip3:25`, usually inside the AV jack) as power is applied.
2. Flash straight to LBA `0x0`:
   ```sh
   cargo run --release -p linuxbox-cli -- flash
   # Executed sequence:
   # sudo rkdeveloptool db .linuxbox/cache/rk322x_miniloader_at_v2.56.bin
   # sudo rkdeveloptool wl 0x0 .linuxbox/out/linuxbox-fusion-btv-e9-xt-mx5.img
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
2. Run `linuxbox flash` (`builder_cmd.rs` filters Docker distros out of `wsl -l -q` and invokes `rkdeveloptool db` -> `wl 0x0` -> `rd` inside your WSL2 Linux distro automatically):
   ```powershell
   cargo run --release -p linuxbox-cli -- flash
   ```
   *(Alternatively, use Windows `RKDevTool` / `upgrade_tool` pointing at `.linuxbox\out\linuxbox-fusion-<board>.img`.)*

---

## 3. Bootloader eMMC Layout & Cold-Boot Backup (`btv-e9-xt-mx5`)

From [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml) (`[storage]`):
- `sector_bytes = 512`
- `idbloader`: LBA `64`
- `u-boot FIT`: LBA `16384` (byte offset `0x40000` FIT header; `fdt-1` at `0x184200` on Armbian `2026.04`)
- `trust`: LBA `24576`
- `boot / root partition`: LBA `32768` (`mmcblk2p1` starts `>= 8192` / `4 MiB`)

Always capture a verified 4 MiB backup before patching eMMC U-Boot FIT:
```sh
sudo mkdir -p /var/backups/linuxbox
sudo dd if=/dev/mmcblk2 of=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
sha256sum /var/backups/linuxbox/emmc_bootloader_4mb_orig.img
```

---

## 4. Transactional 7-Phase OTA Pipeline (`linuxbox deploy`)

Once reachable on Ethernet/Wi-Fi, configuration, skin, daemon, and package updates ship cleanly over SSH via `linuxbox deploy`:

```text
1. Preflight SSOT & SSH  ─► Validates linuxbox.toml + board + edition + remote + profiles + sources
2. Stage & Manifest      ─► Renders /etc/linuxbox/*, overlay DTS, build-plan.json + SHA-256 manifest
3. Plan & Diff vs Box    ─► Compares staged SHA-256 map against remote manifest (--plan stops here)
4. Lock & Snapshot       ─► Saves rollback archive + preserves 4 MiB bootloader backup on box
5. Apply OTA Bundle      ─► Uploads changed assets, cleans bloat/legacy units, updates clockless OpenRC deptree
6. Verify Gate           ─► Runs `linuxbox test --suite linuxtv`; triggers automatic rollback on failure
7. Commit State          ─► Records final manifest SHA-256 and restores LinuxTV (`Pong` JSON-RPC check)
```

Useful variants:
- `linuxbox deploy --plan --host <BOX_IP>`: dry-run diff showing exact changed files.
- `linuxbox deploy --host <BOX_IP> --skip-packages --suite linuxtv`: fast OTA update preserving all streaming logins (`Disney+`, `Netflix`, `YouTube`).
- `linuxbox test --host <BOX_IP> --suite linuxtv`: verifies `CMA 128M`, Mali-400 GBM, JSON-RPC `:8085`, Widevine, IR actions, and `/extlinux/extlinux.conf`.

---

## 5. CI/CD & Release Automation

- [`.github/workflows/ci.yml`](../.github/workflows/ci.yml): runs `linuxbox validate`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, all 6 `schemas/*.schema.json` freshness checks (`git diff --exit-code schemas/`), offline Python unit tests (`tests/python/`), `bash -n`, and pure LF enforcement.
- [`.github/workflows/build-image.yml`](../.github/workflows/build-image.yml): builds and checks images across `fusion`, `tv`, `pcbox`, `core`, `libreelec`, and `armbian`.
- [`.github/workflows/release.yml`](../.github/workflows/release.yml): cross-compiles multi-OS `linuxbox` binaries and produces `releases-manifest.json` on `v*` tags.
