# RK322x Safety Notes for LED Work

- Forbidden: all `[[protected_gpios]]` (`1:3` spk-en, `1:11` IR receiver, `1:17` SD card-detect, `2:11` HDMI PHY regulator, `2:26` Wi-Fi reset, `3:20`/`3:22` USB 5V, `3:25` Reset/Maskrom).
- Forbidden: critical bus pins (SDMMC `1:16..21`, eMMC `1:22..31` + `2:7`, UART2 `1:10..11`) and input-only 8 mA pads `gpiochip2:0..6`.
- Forbidden: any pin whose `mux_owner != (MUX UNCLAIMED)` in `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins`.
- Hi-Z latch: closing `/dev/gpiochip*` does not return `SWPORTA_DDR` to input. Always `low -> high -> hiz` (or `hiz_others=true`) before releasing a pin.
- These limits apply only when the board SoC is RK322x; other SoCs rely on their own `[[protected_gpios]]`.
