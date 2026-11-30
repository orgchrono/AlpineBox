---
name: rk322x-led-optical-calibration
description: >-
  Guides non-destructive RK322x LED pin discovery, Tri-State and PWM duty calibration,
  dimmer verification, and live HTTP/iVCam optical calibration for AlpineBox TV Boxes.
  Use when mapping unknown LED GPIOs, adjusting led_vision HSV thresholds, tuning
  PWM duty or global intensity dimming, or running btv leds calibrate --camera.
---

# Calibração Óptica & PWM de LEDs RK322x (AlpineBox)

Procedimento determinístico para descobrir fiação física real, evitar latches residuais e vazamento óptico em acrílico, calibrar cores via câmera e validar brilho/dimmer.

## Pré-requisitos & Segurança
1. Mantenha o cabo Ethernet conectado na Box (`box@192.168.100.44`) durante toda a sessão.
2. Nunca toque em `protected_gpios`, `RK322X_CRITICAL_BUS_PINS` ou `gpiochip2:0..6`.
3. Consulte a referência confirmada da placa BTV E9 em [xt-mx5-v01-hardware.md](./references/xt-mx5-v01-hardware.md) antes de assumir novos pinos.

## Passo 1 — Sondagem Elétrica e Poda (Sem Câmera)
Execute via CLI com o binário compilado (`target/debug/btv` ou `cargo run --bin btv --`):
```sh
btv leds inspect --config btv.example.toml --host 192.168.100.44
btv leds electrical-probe --config btv.example.toml --host 192.168.100.44
```
Pinos com carga real retornam pontuação alta (`external_pullup_load`, `pullup_active_low_candidate`, `pulldown_or_load`). Note que o driver do kernel `gpio-leds` (`working [timer]`) é desvinculado automaticamente.

## Passo 2 — Isolamento Óptico Sem Latch Residual
No `--gpio-rpc`, **sempre** garanta que o comando `sudo` não leia o stdin JSON-line:
```sh
sudo -n true 2>/dev/null || printf '%s\n' '<pw>' | sudo -S -v 2>/dev/null; exec sudo -n /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --gpio-rpc
```
Ao varrer candidatos via RPC:
1. Inicialize todos os candidatos não-trilho em `"hiz"` antes do frame `REF` (limpa latches deixados por `OUT HIGH` anteriores).
2. Teste cada pino na ordem **`low -> high -> hiz`** usando `"hiz_others": true` quando mantiver pino-trilho compartilhado (como `gpiochip3:21=high`).
3. Gere grade (contact sheet) cobrindo as 3 janelas (`POWER`, `NET`, `IR`) e **inspecione visualmente a imagem**, não apenas deltas numéricos (brilho/halo de um LED pode invadir a janela vizinha no acrílico).

## Passo 3 — Calibração Automática por Câmera (`btv leds calibrate --camera`)
1. Para câmera no celular (IP Webcam `/shot.jpg` ou `/video`) ou ponte HTTP local alimentada pelo `e2eSoft iVCam` (crop justo sobre o painel frontal):
   ```sh
   btv leds calibrate --config btv.example.toml --host 192.168.100.44 --window net --pins gpiochip2:8,gpiochip2:14 --camera http://127.0.0.1:<PORT>/shot.png --settle-ms 450 --out .btv/net-vision-calib.json
   ```
2. Confira as amostras HSV em `camera_diagnostics`:
   - `led_vision.rs` usa `192.0°` como teto de `green` antes de `blue` para absorver verde-esmeralda (`~165–173°`) sob auto white balance de câmera.
   - Se cores de câmera deslocarem um limite, ajuste `classify_matrix_samples` em `crates/btv-cli/src/led_vision.rs`, recompile e valide com grade anotada.
3. Importe quando validado:
   ```sh
   btv leds import .btv/net-vision-calib.json
   ```

## Passo 4 — Sintonia de Mistura PWM (`duty`) e Dimmer Global (`intensity`)
- Quando um pino compartilhado vazar luz para outro LED (ex.: `POWER` em 100% tornando `NET` vermelho em laranja), reduza o `duty` da receita base em `[[led_states]]` (ex.: `duty = 35` em `green` no `gpiochip3:21`) em vez de sacrificar o isolamento lógico das janelas.
- Cores intermediárias (`orange`, `net_lime`, `net_orange`) usam `duty` (`1..99`) com PWM `time.sleep` puro a 100 Hz no daemon.
- Verifique ao vivo todos os estados e níveis de dimmer após deploy:
  ```sh
  btv leds status --config btv.example.toml --host 192.168.100.44
  btv leds semantic --config btv.example.toml --host 192.168.100.44 warning
  btv leds state --config btv.example.toml --host 192.168.100.44 net_red_strong
  btv leds set --config btv.example.toml --host 192.168.100.44 --power-mode green_pure --intensity 40 --net-mode activity
  ```
- Ao concluir testes, restaure `--power-mode green_pure --intensity 100 --net-mode activity` e `semantic online`, conferindo `0 [MISSING]` em `btv leds status`.
