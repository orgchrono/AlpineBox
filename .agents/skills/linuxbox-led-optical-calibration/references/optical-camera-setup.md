# Optical Camera Setup (IP Webcam / iVCam / ADB)

`linuxbox leds calibrate --camera <URL>` accepts any HTTP endpoint that returns a single JPEG/PNG per request (or an MJPEG stream; see `led_vision.rs`).

## Android - IP Webcam
1. Install "IP Webcam", start the server (default port `8080`), and lock exposure, white balance, and focus so HSV stays stable.
2. Over Wi-Fi: `--camera http://<PHONE_IP>:8080/shot.jpg`.
3. Over USB (recommended, no Wi-Fi drops; requires USB debugging):
   ```sh
   adb devices
   adb forward tcp:8081 tcp:8080
   --camera http://127.0.0.1:8081/shot.jpg
   ```
   Remove the tunnel afterwards: `adb forward --remove tcp:8081`.

## iOS or Android - e2eSoft iVCam
iVCam exposes a virtual webcam on the PC, not an HTTP URL. Use a small local bridge that serves the latest frame as `http://127.0.0.1:<PORT>/shot.png`, then pass that URL to `--camera`.

## Framing and lighting
- Aim at the front-panel windows (`POWER`, `NET`, `IR`) with the room dim and the screen off; keep the camera fixed between samples.
- Use `--settle-ms 450` so the LED stabilizes before capture.
- Confirm results visually (not only deltas) and keep `camera_diagnostics` with the calibration JSON.
