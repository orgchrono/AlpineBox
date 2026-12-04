# BTV E9 / R29 Hardware Reference (`XT-MX5_V01`, RK3229)

Confirmed by a clean optical sweep over the 71 safe free GPIOs using iVCam.

## Active vs. inactive pins
- **Active on the two bicolor LEDs**:
  - `gpiochip3:21` (`GPIO3_C5`, `power_ok`): green rail of `POWER` (slight acrylic coupling into `NET`/`IR` at 100%).
  - `gpiochip0:1` (`GPIO0_A1`, `power_standby`, internal pull-up): red channel of `POWER` (`hiz` leaks about 2%, too weak in bright rooms; `high@18` = weak red for standby; `high` = strong; `low` = off).
  - `gpiochip2:8` (`GPIO2_B0`, `net_link`, 8 mA): green channel of `NET`.
  - `gpiochip2:14` (`GPIO2_B6`, `net_err`, 8 mA): red channel of `NET`.
- **No optical effect**: `gpiochip0:0`, `gpiochip2:9`, `gpiochip0:17`, `gpiochip0:25`, `gpiochip1:7` (`working` driver). The `IR` window only receives light bleed through the acrylic.

## Calibrated truth table (`boards/btv-e9-xt-mx5.toml`)
- `power`: `green` (`3:21=high@35, 0:1=low`), `lime` (`3:21=high@35, 0:1=high`), `orange` (`3:21=high@12, 0:1=high`), `red_weak` (`3:21=low, 0:1=high@18`), `red_strong` (`3:21=low, 0:1=high`), `power_off` (`3:21=low, 0:1=low`).
- `net`: `net_green` (`2:8=high@25, 2:14=low`), `net_lime` (`2:8=high@18, 2:14=high@55`), `net_orange` (`2:8=high@4, 2:14=high@60`), `net_red_weak` (`2:8=low, 2:14=high@14`), `net_red_strong` (`2:8=low, 2:14=high`), `net_off` (`2:8=low, 2:14=low`).
- `all`: `off` (`3:21=low, 0:1=low, 2:8=low, 2:14=low`).

## Global dimmer (`intensity_pct`)
Perceptual gamma 2.0 in the native `led-daemon` (Python `led-ctl` fallback):
- `100%` -> factor `1.00` (`green` `3:21=35%`, `net_green` `2:8` static high).
- `40%` -> factor `0.16` (`3:21=6%`, `2:8=16%`).
- `15%` -> factor `0.0225` (`3:21=1%`, `2:8=2%`).
- `low` and `hiz` states stay static (0% CPU).
