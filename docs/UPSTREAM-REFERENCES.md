# AlpineBox — Upstream References Matrix & Fork Reproducibility Guide

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

This document centralizes every external upstream source used by **AlpineBox** (formerly the *BTV E9 Nura Fusion* prototype), declared as a **Single Source of Truth (SSOT)** in [`sources.toml`](../sources.toml) and propagated to target boards at `/etc/btv/sources.json`.

Any contributor forking this repository never has to hunt scattered URLs across shell scripts: consult [`sources.toml`](../sources.toml) and use `btv sources list`, `btv sources check`, and `btv sources fetch`.

---

## Overview of the Three Upstream Pillars

AlpineBox fuses three upstream ecosystems onto Rockchip RK322x SoCs (ARMv7 Cortex-A7 + Mali-400 MP2 + V4L2-Request VPU):

| Pillar / Upstream | Role in AlpineBox | Repo / Runtime Integration | Canonical URL | Integrity Check |
| :--- | :--- | :--- | :--- | :--- |
| **1. Armbian (`rk322x-box`)** | Bootloader (`idbloader`/`u-boot`/`trust`), `current-rockchip` Linux kernel (`6.18.x`), `/lib/modules`, `/lib/firmware`, `rk322x-box.dtb`, and overlays (`.dtbo`) | [`builder/build-image.sh`](../builder/build-image.sh) (`fusion` & `armbian`) + [`builder/patch-dtb.py`](../builder/patch-dtb.py) | <https://armbian.com/boards/rk322x-box> · <https://github.com/armbian/community/releases> | Pinned in `[images.armbian]` + automatic fallback via GitHub Releases API (`sha256:` digest) |
| **2. Nura (ex-postmarketOS) + Alpine Linux (`armv7`)** | Historical rootfs base `rockchip-rk322x` (`ID=nura`, `ID_LIKE=alpine`), OpenRC, `pmbootstrap`/`pmaports`, and `alpine-minirootfs` `edge` (`main`, `community`, `testing`) | [`builder/build-image.sh`](../builder/build-image.sh) + [`profiles/`](../profiles/) + self-contained `Nura-*` themes in [`assets/desktop/`](../assets/desktop/) | <https://nura.eco/> · <https://wiki.nura.eco/wiki/Generic_RK322X_(rockchip-rk322x)> · <https://dl-cdn.alpinelinux.org/alpine> | `[alpine].minirootfs_sha256` pinned in [`sources.toml`](../sources.toml) |
| **3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)** | Dedicated `libreelec` target image, VPU/RGA/DRM/DMA-Heap/CEC permissions, and **Kodi 21 Omega (GBM)** + streaming add-ons + runtime Widevine CDM | [`profiles/linuxtv.toml`](../profiles/linuxtv.toml), [`btv-linuxtv-setup`](../assets/usr-local-bin/btv-linuxtv-setup), [`btv-linuxtv-init`](../assets/usr-local-bin/btv-linuxtv-init), [`99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) | <https://ilmich.libreelec.tv/> · <https://mirrors.kodi.tv/addons/omega/addons.xml.gz> · <https://slyguy.uk/> | `[images.libreelec].sha256` pinned in [`sources.toml`](../sources.toml); Widevine verified via MD5 manifest + `dlopen` |
| **Rockchip (`rkbin` / `rkdeveloptool`)** | USB Maskrom miniloader (`rk322x_miniloader_at_v2.56.bin`, VID `2207` / PID `320b`) and eMMC flashing tool | `btv flash` ([`builder_cmd.rs`](../crates/btv-cli/src/builder_cmd.rs)) | <https://github.com/rockchip-linux/rkbin> · <https://github.com/rockchip-linux/rkdeveloptool> | `[rkbin].loader_sha256` pinned in [`sources.toml`](../sources.toml) |

---

## 1. Armbian (`rk322x-box` / CSC `jock` / Paolo Sabatino)

- **Role in image builds (`--target fusion` and `--target armbian`):**
  - Unpacks the base Armbian image, preserves `/boot`, `/lib/modules`, `/lib/firmware`, the raw eMMC bootloader sectors, and extracts `rk322x-box.dtb` + `.dtbo`.
  - Applies `rk322x-emmc.dtbo` + board LED overlay when present and runs [`builder/patch-dtb.py`](../builder/patch-dtb.py) to enable Mali-400 GPU, HDMI, IR, MMC, SARADC, and silence kernel boot LEDs (`default-state = "off"` + `cma=128M`).
  - Optionally patches U-Boot FIT `fdt-1` (`--uboot-fdt`) so EPHY `phy-pins` stay pulled down until Linux claims `gpio-leds`.
- **Rolling `trunk.*` tags & automatic resolution:**
  - [`armbian/community`](https://github.com/armbian/community/releases) periodically prunes old `trunk.*` tags, and some releases lack `rk322x` assets.
  - Current pinned release in [`sources.toml`](../sources.toml): **`Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz`**.
  - When a pinned URL returns HTTP 404, `resolve_image_source()` in [`builder_cmd.rs`](../crates/btv-cli/src/builder_cmd.rs) queries `releases_api_url` (`https://api.github.com/repos/armbian/community/releases?per_page=10`), finds the first asset matching `asset_contains` (`["Rk322x-box", "trixie_current", "_minimal.img.xz"]`), and verifies its GitHub `sha256:` digest.
- **Source & SD Multitool utility:**
  - Armbian RK322x build framework: <https://github.com/paolosabatino/armbian-build>.
  - **Multitool (`images.multitool`)**: optional SD recovery/flash helper by `jock` referenced via the Armbian forum thread (<https://forum.armbian.com/topic/12656-csc-armbian-for-rk322x-tv-boxes/>).

---

## 2. Nura (ex-postmarketOS `rockchip-rk322x`) & Alpine Linux

- **Rebrand context (`postmarketOS` → `Nura`):**
  - Upstream rebranded from *postmarketOS* to **Nura** (<https://nura.eco/>). On box, `/etc/os-release` reports `ID="nura"`, `ID_LIKE="alpine"`.
  - Legacy `gitlab.postmarketos.org/postmarketOS/{pmbootstrap,pmaports}` now point to `gitlab.nura.eco/nura/{pmbootstrap,pmaports}` and `mirror.nura.eco/postmarketos/main`.
  - Canonical device wiki: <https://wiki.nura.eco/wiki/Generic_RK322X_(rockchip-rk322x)>.
- **Two supported rootfs paths in `builder/build-image.sh` (`--target fusion`):**
  1. **Path A — Autonomous bootstrap (CI / fork default):** fetches `alpine-minirootfs-3.24.4-armv7.tar.gz` from `dl-cdn.alpinelinux.org/alpine`, verifies `[alpine].minirootfs_sha256`, enables `edge/{main,community,testing}`, and installs SSOT packages via `qemu-arm-static` + `apk`.
  2. **Path B — Local `pmbootstrap` chroot/image (optional):** reuses `~/pmb_work/chroot_rootfs_rockchip-rk322x` or `~/pmb_export/rockchip-rk322x.img` when present.
- **Self-contained `Nura-*` desktop branding:**
  - SVG icons (`assets/desktop/icons/`), `.desktop` launchers (`assets/desktop/desktop-entries/`), Firefox policy/profile (`nura.default`), and theme variants (`Nura-CyberDark`, `Nura-Nordic-Blue`, `Nura-MacOS-Glass`) live completely inside [`assets/desktop/`](../assets/desktop/).

---

## 3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)

- **Target `libreelec` & VPU/DRM hardware permissions:**
  - Builds maintained by `ilmich`:
    - Index: <https://ilmich.libreelec.tv/>
    - Pinned series (`libreelec-12`, Kodi 21 Omega): `LibreELEC-RK322X.arm-12.2-nightly-20260311-1b9970a-rk322x.img.gz` (SHA-256 `6d0a24f734387f409cfc0c5df44193f2af791a8bf740d4f978bd6e29602f2d29`).
    - Source tree: <https://github.com/ilmich/LibreELEC.tv>.
  - udev VPU/RGA/DRM/DMA-Heap/CEC permissions live in [`assets/etc/udev/99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) and [`assets/desktop/mpv.conf`](../assets/desktop/mpv.conf).
- **LinuxTV runtime (`Kodi 21 Omega GBM` + `v4l2-request` VPU):**
  - Packages declared in [`profiles/linuxtv.toml`](../profiles/linuxtv.toml).
  - [`btv-start-linuxtv`](../assets/usr-local-bin/btv-start-linuxtv) reads SSOT parameters from `/etc/btv/runtime.env`, applies CPU governor (`BTV_CPU_GOVERNOR`, default `schedutil` with `ondemand` fallback), Mali-400 GPU `simple_ondemand` with fast `BTV_GPU_POLLING_MS=50` scaling up to `500 MHz`, isolates `LD_PRELOAD=/usr/local/lib/libbtv-wvcompat.so` (`fcntl64` shim) and `LD_LIBRARY_PATH=/usr/local/lib/btv-ffmpeg-v4l2request` (`FFmpeg 6.0.1` built with LibreELEC-12.2 `v4l2-request`/`v4l2-drmprime` patches for `rkvdec`/`hantro`/`rockchip-rga` + CPU fallback), launches with `ionice -c 2 -n 0 nice -n -5`, runs `btv-linuxtv-init` (localized `skin.alpinebox` rev 8 in `en_gb`/`pt_br`/`es_es` with adaptive uncropped streaming thumbnails, automatic offline QR overlays via `service.alpinebox.accounts` and [`btv-account-hub`](../assets/usr-local-bin/btv-account-hub) + Web Hub `/accounts`, YouTube `hq720` 16:9 + Amazon VOD Wall `500` sync, 40 MB cache, EDID-aware `1080p60` TV vs `720p60` BMD HDMI ceiling, 48 kHz ALSA HDMI), and restores desktop settings cleanly on exit.
- **Reproducible VPU FFmpeg build (`build-ffmpeg-v4l2request.sh`):**
  - Downloads `ffmpeg-6.0.1.tar.xz` (SHA-256 `9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623`) and the 3 pinned `LibreELEC-12.2` patches, checks ABI symbols against `/usr/bin/kodi-gbm`, and installs into `/usr/local/lib/btv-ffmpeg-v4l2request`.
- **Target split in [`builder/build-image.sh`](../builder/build-image.sh):**
  - `--target desktop`: Lightweight E16 + Hub image without Kodi/LinuxTV.
  - `--target libreelec`: Dedicated LibreELEC RK322x image with AlpineBox DTB, IR keymap, and LED controller.
  - `--target fusion`: Dual-Mode image switching between Desktop E16 and LinuxTV Kodi GBM in ~3 seconds or via `extlinux.conf`.
- **Runtime Widevine ARMv7 & add-on repositories via SSOT:**
  - `[kodi]` in [`sources.toml`](../sources.toml) lists `widevine_modules_url`, `widevine_base_url`, and all 4 repositories (`kodi_omega`, `slyguy`, `castagnait`, `sandmann79`), consumed at runtime via `/etc/btv/sources.json` by `load_kodi_sources()` in [`btv-linuxtv-setup`](../assets/usr-local-bin/btv-linuxtv-setup).

---

## 4. Quick Fork Checklist

1. **Validate SSOT & inspect upstream catalog:**
   ```sh
   cargo run --release -p btv-cli -- --config btv.example.toml validate
   cargo run --release -p btv-cli -- --config btv.example.toml sources list
   cargo run --release -p btv-cli -- --config btv.example.toml sources check
   ```
2. **Create local config (`btv.toml`, git-ignored):**
   ```sh
   cargo run --release -p btv-cli -- init
   ```
3. **Pre-fetch & verify artifacts in `.btv/cache/`:**
   ```sh
   cargo run --release -p btv-cli -- sources fetch --target all
   ```
4. **Build image from scratch and flash directly to eMMC:**
   ```sh
   cargo run --release -p btv-cli -- build --target fusion --compress
   cargo run --release -p btv-cli -- flash
   ```
5. **Deploy OTA updates over Ethernet/Wi-Fi:**
   ```sh
   cargo run --release -p btv-cli -- discover
   cargo run --release -p btv-cli -- deploy --host <BOX_IP>
   ```

**Tracked in Git vs. Local Cache:**
- **Tracked in Git:** Rust workspace (`crates/`), SSOT manifests (`boards/`, `profiles/`, `btv.example.toml`, `sources.toml`), exported JSON schemas (`schemas/`), assets (`assets/`), builders (`builder/`), tests (`tests/`), and documentation (`docs/`).
- **Git-ignored (`.btv/`, `target/`, `btv.toml`):** downloaded images/loaders (`.btv/cache/`), built images (`.btv/out/`), staging bundles (`.btv/stage/`), eMMC backups (`.btv/backups/`), and runtime CDM/add-ons (`libwidevinecdm.so` under `/home/<user>/.kodi/`).

---

## 5. Credits, Attribution & Upstream Licenses

| Component / Project | Scope | Upstream License | Link |
| :--- | :--- | :--- | :--- |
| **AlpineBox** | Rust SSOT CLI, Web Hub, IR/LED daemons, DTB/U-Boot FIT patchers, LinuxTV skin/VPU | MIT ([`LICENSE`](../LICENSE)) | <https://github.com/orgchrono/AlpineBox> |
| **Armbian & `rk322x-box` (`jock`, `paolosabatino`)** | U-Boot/kernel/overlays for Rockchip RK322x and `trixie_current` base images | GPLv2 | <https://armbian.com/boards/rk322x-box> · <https://github.com/paolosabatino/armbian-build> |
| **Nura (ex-postmarketOS)** | Historical `rockchip-rk322x` OpenRC rootfs port (`pmbootstrap`/`pmaports`) | GPLv3 | <https://nura.eco/> · <https://gitlab.nura.eco/nura/pmaports> |
| **Alpine Linux** | Lightweight `armv7` rootfs & `apk` package base | MIT / GPL (per package) | <https://alpinelinux.org/> |
| **LibreELEC RK322x (`ilmich`)** | RK322x LibreELEC images and VPU/RGA/DRM/DMA-Heap reference rules | GPLv2 | <https://ilmich.libreelec.tv/> · <https://github.com/ilmich/LibreELEC.tv> |
| **Kodi (`xbmc`)** | Open-source 10-foot media center (`kodi-gbm`) | GPLv2+ | <https://kodi.tv/> |
| **SlyGuy / CastagnaIT / Sandmann79** | Third-party streaming add-ons & repos (user-installed at runtime) | Various | <https://slyguy.uk/> · <https://github.com/CastagnaIT/plugin.video.netflix> · <https://github.com/Sandmann79/xbmc> |
| **Rockchip (`rkbin` / `rkdeveloptool`)** | DDR/Trust/Maskrom miniloaders & USB eMMC flashing tool | Proprietary blobs (`rkbin`) / GPLv2 (`rkdeveloptool`) | <https://github.com/rockchip-linux/rkbin> · <https://github.com/rockchip-linux/rkdeveloptool> |

> [!IMPORTANT]
> **`libwidevinecdm.so` (Google Widevine CDM):** third-party proprietary binary. This repository **never** bundles or redistributes `libwidevinecdm.so`; when enabled by the user via `btv-linuxtv-setup`, it is fetched at runtime on the user's own device directly from upstream.
