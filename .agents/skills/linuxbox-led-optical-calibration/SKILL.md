---
name: linuxbox-led-optical-calibration
description: >-
  Guides non-destructive LED GPIO discovery, tri-state and PWM duty calibration, dimmer verification,
  and live camera-based optical calibration (Android IP Webcam or e2eSoft iVCam, optionally tunneled
  over ADB) for LinuxBox TV boxes. Use when mapping unknown LED GPIOs, adjusting led_vision HSV
  thresholds, tuning PWM duty or global intensity, or running linuxbox leds calibrate --camera.
---

# Optical LED Discovery and PWM Calibration

Deterministic procedure to find the real LED wiring, avoid residual latches and acrylic light bleed, calibrate colors with a camera, and validate brightness/dimmer.

## Prerequisites and safety
1. Keep Ethernet connected during the session (`box@<BOX_IP>`).
2. Never touch `[[protected_gpios]]`, SoC critical bus pins, or input-only pads (see `linuxbox-security-and-hardware-guards` and [references/rk322x-safety.md](./references/rk322x-safety.md)).
3. For the confirmed BTV E9 / XT-MX5 wiring see [references/xt-mx5-v01-hardware.md](./references/xt-mx5-v01-hardware.md) before assuming new pins.

## Step 1 - Electrical probe (no camera)
```sh
linuxbox leds inspect --config linuxbox.toml --host <BOX_IP>
linuxbox leds electrical-probe --config linuxbox.toml --host <BOX_IP>
```
Pins with real load score high (`external_pullup_load`, `pullup_active_low_candidate`, `pulldown_or_load`). The kernel `gpio-leds` driver is unbound automatically.

## Step 2 - Optical isolation without residual latch
For `--gpio-rpc`, make sure `sudo` never reads the JSON-line stdin:
```sh
sudo -n true 2>/dev/null || printf '%s\n' '<pw>' | sudo -S -v 2>/dev/null; exec sudo -n /usr/bin/python3 -u /usr/local/bin/led-ctl --gpio-rpc
```
1. Initialize non-rail candidates as `"hiz"` before the `REF` frame.
2. Test each pin in order `low -> high -> hiz`, using `"hiz_others": true` while a shared rail stays high.
3. Capture all windows (`POWER`, `NET`, `IR`) and inspect the image visually; acrylic halo can leak into a neighbor window.

## Step 3 - Camera setup and automatic calibration
See [references/optical-camera-setup.md](./references/optical-camera-setup.md) for the three supported sources:
- **Android IP Webcam** over Wi-Fi: `http://<PHONE_IP>:8080/shot.jpg`
- **Android IP Webcam over USB (no Wi-Fi jitter)**: `adb forward tcp:8081 tcp:8080`, then `http://127.0.0.1:8081/shot.jpg`
- **e2eSoft iVCam** (iOS or Android) via a local HTTP snapshot bridge: `http://127.0.0.1:<PORT>/shot.png`

```sh
linuxbox leds calibrate --config linuxbox.toml --host <BOX_IP> --window net --pins <chip:line,chip:line> --camera <SNAPSHOT_URL> --settle-ms 450 --out .linuxbox/net-vision-calib.json
linuxbox leds import .linuxbox/net-vision-calib.json
```
Check `camera_diagnostics` HSV samples. `crates/linuxbox-cli/src/led_vision.rs` caps `green` at `192.0` degrees before `blue`; if a camera shifts a threshold, adjust `classify_matrix_samples` and rebuild.

## Step 4 - PWM duty and global dimmer
- When a shared pin leaks light to another LED, lower the recipe `duty` in `[[led_states]]` instead of sacrificing logical isolation.
- Intermediate colors use `duty` (`1..99`) driven by the native `linuxbox-daemon led-daemon` (60 Hz PWM thread, 0% CPU when static); `intensity_pct` uses gamma 2.0.
- Verify live after deploy:
  ```sh
  linuxbox leds status   --config linuxbox.toml --host <BOX_IP>
  linuxbox leds semantic --config linuxbox.toml --host <BOX_IP> warning
  linuxbox leds state    --config linuxbox.toml --host <BOX_IP> net_red_strong
  linuxbox leds set      --config linuxbox.toml --host <BOX_IP> --power-mode green_pure --intensity 40 --net-mode activity
  linuxbox test --suite leds --host <BOX_IP>
  ```
- Restore `--power-mode green_pure --intensity 100 --net-mode activity` and `semantic online`; `leds status` must show `0 [MISSING]`.
