# Referência de Hardware BTV E9 / R29 (`XT-MX5_V01` — RK3229)

Resultado confirmado por varredura óptica limpa nos 71 GPIOs livres seguros via `iVCam`:

## Pinos Ativos vs. Pinos Sem Efeito
- **Ativos nos 2 LEDs bicolores**:
  - `gpiochip3:21` (`GPIO3_C5` / `power_ok`): trilho verde do `POWER` (com leve acoplamento óptico no acrílico até `NET`/`IR` a 100%).
  - `gpiochip0:1` (`GPIO0_A1` / `power_standby`, pull-up interno): canal vermelho do `POWER` (`hiz` = vazamento fraco ~2% insuficiente em ambiente claro; `high@18` = vermelho fraco visível para standby; `high` = forte; `low` = desligado).
  - `gpiochip2:8` (`GPIO2_B0` / `net_link`, 8 mA): canal verde do `NET`.
  - `gpiochip2:14` (`GPIO2_B6` / `net_err`, 8 mA): canal vermelho do `NET`.
- **Sem efeito óptico**: `gpiochip0:0`, `gpiochip2:9`, `gpiochip0:17`, `gpiochip0:25`, `gpiochip1:7` (driver `working`). A janela `IR` recebe apenas vazamento óptico pelo acrílico.

## Tabela-Verdade Calibrada (`boards/btv-e9-xt-mx5.toml`)
- `power`: `green` (`3:21=high@35, 0:1=low`), `lime` (`3:21=high@35, 0:1=high`), `orange` (`3:21=high@12, 0:1=high`), `red_weak` (`3:21=low, 0:1=high@18`), `red_strong` (`3:21=low, 0:1=high`), `power_off` (`3:21=low, 0:1=low`).
- `net`: `net_green` (`2:8=high@25, 2:14=low`), `net_lime` (`2:8=high@18, 2:14=high@55`), `net_orange` (`2:8=high@4, 2:14=high@60`), `net_red_weak` (`2:8=low, 2:14=high@14`), `net_red_strong` (`2:8=low, 2:14=high`), `net_off` (`2:8=low, 2:14=low`).
- `all`: `off` (`3:21=low, 0:1=low, 2:8=low, 2:14=low`).

## Dimmer Global (`intensity_pct`)
Escala perceptual gamma 2.0 no daemon (`/usr/local/bin/led-ctl`):
- `100%` -> fator `1.00` (`green` `3:21=35%`, `net_green` `2:8=static high`).
- `40%` -> fator `0.16` (`3:21=6%`, `2:8=16%`).
- `15%` -> fator `0.0225` (`3:21=1%`, `2:8=2%`).
- Estados `low` e `hiz` permanecem estáticos (0% CPU).
