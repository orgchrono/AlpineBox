---
name: rk322x-led-optical-calibration
description: >-
  Guides non-destructive RK322x LED pin discovery, Tri-State and PWM duty calibration,
  dimmer verification, and live HTTP/iVCam optical calibration for LinuxBox TV Boxes.
  Use when mapping unknown LED GPIOs, adjusting led_vision HSV thresholds, tuning
  PWM duty or global intensity dimming, or running linuxbox leds calibrate --camera.
---

# Calibração Óptica & PWM de LEDs RK322x (LinuxBox)

Procedimento determinístico para descobrir fiação física real, evitar latches residuais e vazamento óptico em acrílico, calibrar cores via câmera e validar brilho/dimmer.

## Pré-requisitos & Segurança
1. Mantenha o cabo Ethernet conectado na Box (`box@<BOX_IP>`) durante toda a sessão.
2. Nunca toque em `[[protected_gpios]]`, `RK322X_CRITICAL_BUS_PINS` ou `gpiochip2:0..6`.
3. Consulte a referência confirmada da placa BTV E9 em [xt-mx5-v01-hardware.md](./references/xt-mx5-v01-hardware.md) antes de assumir novos pinos.

## Passo 1 — Sondagem Elétrica e Poda (Sem Câmera)
Execute via CLI (`linuxbox` ou `cargo run -p linuxbox-cli --`):
```sh
linuxbox leds inspect --config linuxbox.toml --host <BOX_IP>
linuxbox leds electrical-probe --config linuxbox.toml --host <BOX_IP>
```
Pinos com carga real retornam pontuação alta (`external_pullup_load`, `pullup_active_low_candidate`, `pulldown_or_load`). O driver do kernel `gpio-leds` (`working [timer]`) é desvinculado automaticamente.

## Passo 2 — Isolamento Óptico Sem Latch Residual
No `--gpio-rpc`, **sempre** garanta que o `sudo` não leia o stdin JSON-line:
```sh
sudo -n true 2>/dev/null || printf '%s\n' '<pw>' | sudo -S -v 2>/dev/null; exec sudo -n /usr/bin/python3 -u /usr/local/bin/led-ctl --gpio-rpc
```
Ao varrer candidatos via RPC:
1. Inicialize candidatos não-trilho em `"hiz"` antes do frame `REF` (limpa latches deixados por `OUT HIGH` anteriores).
2. Teste cada pino na ordem **`low -> high -> hiz`** usando `"hiz_others": true` ao manter pino-trilho compartilhado (`gpiochip3:21=high`).
3. Gere grade cobrindo as 3 janelas (`POWER`, `NET`, `IR`) e inspecione visualmente a imagem, não apenas deltas numéricos (halo no acrílico pode invadir janela vizinha).

## Passo 3 — Calibração Automática por Câmera (`linuxbox leds calibrate --camera`)
1. Aponte para endpoint HTTP do celular (IP Webcam `/shot.jpg`) ou ponte local alimentada pelo `e2eSoft iVCam`:
   ```sh
   linuxbox leds calibrate --config linuxbox.toml --host <BOX_IP> --window net --pins gpiochip2:8,gpiochip2:14 --camera http://127.0.0.1:<PORT>/shot.png --settle-ms 450 --out .linuxbox/net-vision-calib.json
   ```
2. Confira as amostras HSV em `camera_diagnostics`:
   - `led_vision.rs` usa `192.0°` como teto de `green` antes de `blue` para absorver verde-esmeralda sob auto white balance.
   - Se a câmera deslocar um limite, ajuste `classify_matrix_samples` em [`crates/linuxbox-cli/src/led_vision.rs`](../../../crates/linuxbox-cli/src/led_vision.rs) e recompile.
3. Importe quando validado:
   ```sh
   linuxbox leds import .linuxbox/net-vision-calib.json
   ```

## Passo 4 — Sintonia de Mistura PWM (`duty`) e Dimmer Global (`intensity`)
- Quando um pino compartilhado vazar luz para outro LED, reduza o `duty` da receita base em `[[led_states]]` (ex.: `duty = 35` no `gpiochip3:21`) em vez de sacrificar isolamento lógico.
- Cores intermediárias (`orange`, `net_lime`, `net_orange`) usam `duty` (`1..99`) com PWM `time.sleep` a 100 Hz em `/usr/local/bin/led-ctl`.
- Verifique ao vivo todos os estados e níveis de dimmer após deploy:
  ```sh
  linuxbox leds status --config linuxbox.toml --host <BOX_IP>
  linuxbox leds semantic --config linuxbox.toml --host <BOX_IP> warning
  linuxbox leds state --config linuxbox.toml --host <BOX_IP> net_red_strong
  linuxbox leds set --config linuxbox.toml --host <BOX_IP> --power-mode green_pure --intensity 40 --net-mode activity
  ```
- Ao concluir testes, restaure `--power-mode green_pure --intensity 100 --net-mode activity` e `semantic online`, conferindo `0 [MISSING]` em `linuxbox leds status`.
