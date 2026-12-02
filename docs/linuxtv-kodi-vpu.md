# LinuxTV (Kodi 21 Omega GBM), Hardware VPU & EDID Display Guide

> Language: **English** · [Português (Brasil)](i18n/pt-BR/README.md) · [Español](i18n/es/README.md)

**LinuxTV** is AlpineBox's 10-foot full-screen media center mode powered by **Kodi 21 Omega (DRM/GBM)** running natively on mainline Rockchip RK322x drivers — sharing the same dual-mode eMMC installation as **AlpineBox Desktop (E16 + Web Hub)** with ~3-second switching (`btv-mode-switch linuxtv` / `desktop`).

---

## 1. Extracting Maximum VPU + GPU + CPU Performance (Zero-Freeze Fallback)

The RK3229 SoC (quad-core Cortex-A7 up to `1.2 GHz`, `1024 MB` RAM, Mali-400 MP2 GPU) exposes four V4L2 media devices alongside DRM/KMS:

| Kernel Device / Path | Hardware Engine | Role in LinuxTV |
| :--- | :--- | :--- |
| `/dev/video0` | `rockchip-rga` | 2D scaling, rotation & pixel format conversion |
| `/dev/video1` | `rkvdec` | Hardware stateless V4L2-Request decoder (H.264 / HEVC / VP9 1080p) |
| `/dev/video2` | `rk3399-vpu-enc` | VPU hardware encoder node |
| `/dev/video3` | `rk3399-vpu-dec` | VPU stateless decoder (H.264 / MPEG-2 / VP8) |
| `/sys/class/devfreq/20000000.gpu` | ARM Mali-400 MP2 (Lima) | `200 / 300 / 400 / 500 MHz` UI & video composition (`simple_ondemand`, `50 ms` polling) |
| `/sys/devices/system/cpu/cpufreq/policy0` | Cortex-A7 MP4 | `600 / 816 / 1008 / 1200 MHz` (`schedutil` with automatic `ondemand` fallback + multi-threaded CPU decode fallback) |

All tuning parameters live in `[performance]` inside `boards/<board>.toml` and flow through `/etc/btv/runtime.env`:

1. **Isolated FFmpeg V4L2-Request (`rkvdec` + `hantro`)**:
   - [`builder/build-ffmpeg-v4l2request.sh`](../builder/build-ffmpeg-v4l2request.sh) builds `FFmpeg 6.0.1` with LibreELEC 12.2 `v4l2-request` and `v4l2-drmprime` patches into `/usr/local/lib/btv-ffmpeg-v4l2request`.
   - [`btv-start-linuxtv`](../assets/usr-local-bin/btv-start-linuxtv) injects `LD_LIBRARY_PATH` and `LD_PRELOAD` (`libbtv-wvcompat.so` `fcntl64` shim) **strictly for the Kodi GBM process**, leaving desktop apps clean.
   - Kodi uses `videoplayer.useprimedecoder = true`, `videoplayer.useprimedecoderforhw = true`, and `videoplayer.useprimerenderer = 0` (Direct-to-Plane DRMPRIME). If any unsupported codec profile or Widevine L3 encrypted stream cannot be decoded statelessly by VPU, Kodi seamlessly falls back to multi-threaded Cortex-A7 software decoding without stalling audio or freezing the frame pipeline.
2. **Mali-400 GPU `500 MHz` Burst (`simple_ondemand` + `50 ms` polling)**:
   - Setting `gpu_polling_ms = 50` makes `simple_ondemand` react quickly during menus, fanart fades, and video OSD overlays, boosting cleanly to `500 MHz` without locking the SoC thermal/power envelope at idle.
3. **CPU Governor & Real-Time I/O Scheduling**:
   - `btv-start-linuxtv` applies `BTV_CPU_GOVERNOR` (`schedutil` by default, falling back to `ondemand` with `up_threshold=55`, `sampling_down_factor=2` when `schedutil` is absent in the kernel).
   - Kodi launches wrapped in `ionice -c 2 -n 0 nice -n -5` (best-effort when permitted) so Python streaming add-ons, SQLite catalog queries, and HTTP buffers stay responsive under load.
4. **40 MiB Streaming Read-Ahead Cache (`advancedsettings.xml`)**:
   - `build_advanced_settings_xml()` in [`btv-linuxtv-init`](../assets/usr-local-bin/btv-linuxtv-init) reads `BTV_KODI_CACHE_MB` (default `40` MiB = `41943040` bytes) with `<buffermode>1</buffermode>`, `<readfactor>6.0</readfactor>`, `<chunksize>131072</chunksize>`, `<curlclienttimeout>20</curlclienttimeout>`, `<curllowspeedtime>15</curllowspeedtime>`, and `<usetimeseeking>true</usetimeseeking>`.
   - `cma=128M` is enforced in `/extlinux/extlinux.conf` (via `btv-linuxtv-init --sync-extlinux`) so contiguous CMA DMA buffers never starve 1080p playback.

---

## 2. Smart EDID Display Pipeline (`1080p60` TV vs. `720p60` OBS / Blackmagic)

Legacy HDMI capture hardware such as older **Blackmagic `BMD HDMI`** (`PNP ID = HXA`) advertises `1920x1080` EDID modes whose DTD pixel clock tops out at `74250 kHz` (only `1080i` / `1080p30`, **no `1080p60` DTD**). Attempting `1080p60` on those capture cards yields a black signal in OBS, while TVs (`148500 kHz+`) handle native `1080p60` effortlessly.

`btv-linuxtv-init` solves this automatically at every launch via `_select_kodi_screenmode()`:

| Connected Sink / Override (`BTV_HDMI_MODE`) | Selected Kodi `videoscreen.screenmode` | Result |
| :--- | :--- | :--- |
| `auto` + TV EDID (`max_dtd_pclk_khz > BTV_LEGACY_CAPTURE_MAX_PCLK_KHZ` and `1920x1080` in DRM modes) | `0192001080060.00000pstd` (`1920x1080 @ 60 Hz`) | Full native `1080p60` output on Smart TVs |
| `auto` + Legacy capture card (`mfg == HXA`, `"BMD"`/`"BLACKMAGIC"` monitor name, or `0 < pclk <= 75000 kHz`) | `0128000720060.00000pstd` (`1280x720 @ 60 Hz`) | Instant crystal-clear `720p60` capture in OBS |
| `BTV_HDMI_MODE="1080p30"` (or `obs1080p30`) | `0192001080030.00000pstd` (`1920x1080 @ 30 Hz`) | Full HD 30 fps on BMD HDMI capture |
| `BTV_HDMI_MODE="1080p60"` / `"720p60"` | Forced `1080p60` / `720p60` | Manual pin via `/etc/btv/runtime.env` |

Additionally, `/extlinux/extlinux.conf` normalizes kernel early-boot console to `video=HDMI-A-1:1280x720@60e` so OBS always sees early boot output, and Kodi promotes to `1080p60` automatically when attached to a TV.

---

## 3. 48 kHz ALSA HDMI Audio Invariant (OBS + TVs)

In LinuxTV mode, `pulseaudio` conflicts with direct IEC958/I2S HDMI PCM capture and causes silence in OBS/capture cards. Therefore [`btv-start-linuxtv`](../assets/usr-local-bin/btv-start-linuxtv) and [`btv-linuxtv-init`](../assets/usr-local-bin/btv-linuxtv-init) enforce:
- `pulseaudio --kill` + `pkill -x pulseaudio` before launching `kodi-gbm --audio-backend=alsa`.
- SSOT `[audio]` values rendered from `/etc/btv/runtime.env`:
  - `audiooutput.audiodevice` = `BTV_ALSA_HDMI_DEVICE` (`ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)`)
  - `audiooutput.samplerate` = `BTV_AUDIO_SAMPLE_RATE` (`48000`)
  - `audiooutput.channels = 1` (2.0), `audiooutput.config = 1` (Fixed), `audiooutput.passthrough = false`, `audiooutput.streamsilence = 1`, `audiooutput.guisoundmode = 1`.

---

## 4. `skin.alpinebox` (Rev 9), Kodi Account Router & YouTube Livre

`sync_alpinebox_skin()` builds a fast 16:9 TV skin (`skin.alpinebox`) atop `skin.estuary` with zero hardcoded text:
- **Localized `.po` catalogs**: merges `#32001..#32096` idempotently into `language/resource.language.{en_gb,pt_br,es_es}/strings.po`.
- **Locale-driven Kodi language**: `_resolve_kodi_locale()` maps `BTV_LOCALE` (`en_US.UTF-8`, `en_GB.UTF-8`, `pt_BR.UTF-8`, `es_ES.UTF-8`) to Kodi's `locale.language` and `locale.country` when the language pack is present (with `resource.language.en_gb` fallback).
- **Branded hubs & adaptive Wall thumbnails (`View_500_Wall`)**: dedicated hubs for **Disney+** (`19500`, cyan accent), **Netflix** (`19600`, red accent, automatic Wall viewmode `500` without touching `nf_*.sqlite3`), **YouTube** (`19700`, offering **YouTube Free (No API)**, **YouTube (Google Account)**, and **Setup / Connect YouTube**), **Favorites** (`14000`), **Accounts** (`19400`, with scannable Web Hub QR and 1-click saved account connect), **Files & USB** (`11000`), and **Back to Desktop** (`19800`). `AlpineStreamingCardLayout` and `AlpineIconThumbVar` render native 16:9 artwork, centered vertical posters/square covers over ambient fanart, uncropped channel logos (Pluto/Samsung/Plex), and add-on/folder icons without cropping.
- **3-track Kodi Account Router (`service.alpinebox.accounts` + Web Hub `/accounts`)**:
  - **Track 1 — Google / YouTube (`#google`)**: [`btv-account-hub`](../assets/usr-local-bin/btv-account-hub) exposes a 4-state diagnostic (`api_missing`, `partial`, `ready_for_oauth`, `connected`) reading `settings.xml`, `api_keys.json`, and `access_manager.json`. Both `manager.py` (pre-gate before login) and `service.py` (interception of `key.requirement` / `ytaddon.page.link/keys` dialogs) route QR prompts to `/accounts#google`, where [`btv-web-hub`](../assets/usr-local-bin/btv-web-hub) imports Google Cloud `client_secret_*.json`, live-validates the YouTube Data API v3 key, synchronizes `settings.xml` + `api_keys.json` + `plugin://plugin.video.youtube/api/update/`, and labels remaining OAuth steps (`Passo 1/N`) cleanly.
  - **Zero-API-key YouTube Free (`plugin.video.alpinebox.ytfree`)**: browse BR feeds (`Trending`, `Music`, `Gaming`, `News`, `Sports`), search via YouTube InnerTube/Invidious without Google Cloud keys, save local search history/favorites (`~/.config/btv/ytfree.json`), or launch URLs directly from `/accounts`.
  - **Track 2 — Streaming Subscriptions**: offline ISO/IEC 18004 side-by-side QR overlays via `_patch_dialog_confirm_xml()` (with `AlpineQR.Hint`), `~/.config/btv/accounts.json` (`0600`) saved profile vault, read-only e-mail discovery (`discover_existing_emails()`), `NFAuthenticationKey.key` upload (`0600`) for Netflix, and Kodi JSON-RPC remote keyboard typing.
  - **Track 3 — Free Live TV**: Pluto TV, Samsung TV Plus, and Plex Live grouped separately alongside YouTube Livre.
- **Non-destructive sync**: `sync_slyguy_settings()`, `sync_netflix_settings()`, `sync_youtube_settings()` (`hq720` 16:9 thumbnails & per-video fanart), `sync_amazon_settings()` (Wall viewmode `500` & episode thumbnails), `sync_alpinebox_accounts_addon()`, and `sync_alpinebox_ytfree_addon()` strictly update display/codec/helper keys and **never** erase Disney+ `userdata_*`, Netflix `nf_*.sqlite3`, Amazon `config/`, or YouTube API/OAuth credentials.

---

## 5. Widevine L3 & Streaming Add-ons

[`btv-linuxtv-setup`](../assets/usr-local-bin/btv-linuxtv-setup) reads upstream repository URLs from `/etc/btv/sources.json` (rendered from `sources.toml`), builds `libbtv-wvcompat.so` (`fcntl64` musl/glibc shim), downloads/verifies `libwidevinecdm.so` ARMv7 via `dlopen`, and ensures add-on dependencies (`pycryptodome`, `pillow`, `inputstream.adaptive` set to `1080p`).

> **Note:** Widevine on ARMv7 Linux runs at **Widevine L3**, which streaming providers cap by policy (typically 720p/1080p depending on title and CDN track).

---

## 6. IR Remote Mapping & Capture (`btv-ir-mouse-daemon`)

- Default keymap path is driven by SSOT `BTV_IR_KEYMAP` (`/etc/rc_keymaps/btv_e9.toml`), reloaded automatically on LinuxTV startup.
- Dedicated `--capture` mode logs raw NEC scancodes (`[HH:MM:SS.mmm]` timestamps) to inspect and bind additional buttons (such as **TV**, **Cinema**, **Gear/Settings**, **Menu (3-bars)**, **Mouse**).
- `[power]` button policy (`BTV_IR_POWER_ACTION`, `BTV_POWER_SCANCODES`) supports `standby_3tap_poweroff` (default: 1 press toggles Wake ↔ Standby HDMI+LED; 3 taps within `2500 ms` trigger `btv-led-ctl --shutdown` + `/sbin/poweroff`), `standby_toggle`, or `poweroff`.
