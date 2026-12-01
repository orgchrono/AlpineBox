# AlpineBox — Regras Operacionais & Guardrails SSOT (RK322x / BTV E9)

Este repositório é gerenciado como **Single Source of Truth (SSOT)**. Mantenha estas regras sempre ativas em qualquer tarefa de código, documentação, calibração ou deploy.

## 1. Fluxo SSOT & Fontes Canônicas
- **Hardware da placa**: `boards/<placa>.toml` (ex.: `boards/btv-e9-xt-mx5.toml`) define `[[protected_gpios]]`, `[[leds]]` (com `window`, `channel`, `off_state`, `default_duty`/`standby_duty`), `[led_semantics]` (14 papéis) e `[[led_states]]`. Presets de comportamento ficam em `boards/presets/led-behaviors.toml`.
- **Perfis e máquina**: `profiles/*.toml`, `sources.toml` e `btv.example.toml` (`btv.toml` é local/ignorado; `[leds]`, `[leds.semantics]` e `[power]`). O manifesto [`sources.toml`](sources.toml) (`sources.toml` -> `schemas/sources.schema.json` -> `/etc/btv/sources.json`) é o SSOT único de todas as fontes upstream (Armbian, Nura/Alpine, LibreELEC/Kodi e Rockchip `rkbin`), validado por `validate_sources()` e documentado com matriz de proveniência e atribuições em [`docs/UPSTREAM-REFERENCES.md`](docs/UPSTREAM-REFERENCES.md).
- **Schema & Renderização**: alterações em structs públicas de `crates/btv-schema/src/{board,config,profile,render,validate}.rs` EXIGEM regenerar `schemas/*.schema.json` via `btv schema export`.
- **Assets na Box**: `assets/usr-local-bin/btv-led-ctl` é o único controlador ativo (`v0.9.1+`, atual `v0.9.4`); nunca reintroduzir escrita direta em `/dev/mem` ou edição manual em `legacy/btv.sh`. Na inicialização OpenRC, `btv-leds-early` (`sysinit`) inicia `booting` (`NET` apagado via `net_off`), `btv-boot-ready` (`default`) libera `online` + rede real, e o daemon aplica failsafe (`should_auto_finish_boot` em `40 s` / `/run/openrc/started/local`). Sempre reconstruir `/var/cache/rc/deptree` (`rc-update -u`, com timestamp `2025-01-01 00:00:01` acima dos init scripts em `2025-01-01 00:00:00`) ao alterar serviços OpenRC em RK3229 sem RTC. No kernel/U-Boot, `gmac/phy-pins` (`MUX 2` hardware EPHY) controla `gpiochip2:8` e `gpiochip2:14` até o Linux reivindicá-los via `gpio-leds` em `/rk322x-box-btv.dtb` (`default-state = "off"`).

## 2. Guardrails Críticos de Hardware (RK3229 / BTV E9)
- **Pinos proibidos em probe/calibração/LED**:
  1. Todos os `[[protected_gpios]]` do SSOT (áudio `1:3`, IR `1:11`, SD card-detect `1:17`, HDMI PHY `2:11`, Wi-Fi reset `2:26`, USB Host/OTG `3:20`/`3:22`, botão reset `3:25`).
  2. Todos os `RK322X_CRITICAL_BUS_PINS` em `btv-led-ctl` (SDMMC `1:16..21`, eMMC `1:22..31` + `2:7`, UART2 `1:10..11`).
  3. **`gpiochip2:0..6`**: pinos próximos ao barramento eMMC/NAND (input-only 8 mA) — **NUNCA** testar em varreduras `free_unclaimed` / `--all-free`.
  4. Pinos com `mux_owner != (MUX UNCLAIMED)` em `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins` (I2S, HDMI I2C/CEC/HPD, `pwm1`, `pwm2`, SPDIF).
- **Regra do Latch Hi-Z no RK3229**: fechar o file descriptor de `/dev/gpiochip*` NÃO restaura `SWPORTA_DDR` para input. Ao isolar ou liberar um pino, conduza na ordem `low -> high -> hiz` (ou use `hiz_others=true` no `--gpio-rpc`) antes de `release_pin()`.
- **Não assumir pinagem apenas por `.dtbo`**: na `XT-MX5_V01`, apenas 4 pinos (`gpiochip3:21`, `gpiochip0:1`, `gpiochip2:8`, `gpiochip2:14`) atuam nos LEDs; `gpiochip0:0` e `gpiochip2:9` não produzem efeito óptico. Sempre validar alteração física visualmente.

## 3. Controlador de LEDs, PWM & Dimmer (`btv-led-ctl`)
- `LedPinDrive.state` permanece restrito a `high | low | hiz` (compatível com `--verify-electrical` em `debugfs`); PWM é opcional via `duty: Some(1..=99)` (`high@<duty>` no `leds.conf`).
- `PwmController` roda no daemon a 100 Hz com `time.sleep` puro (**proibido** busy-wait spin-loop; `0%` CPU quando todos os pinos são estáticos).
- O dimmer global (`intensity_pct` `5..100`) e o dimmer específico de standby (`standby_intensity_pct` `5..100`) usam curva perceptual gamma 2.0 (`(pct/100)^2` para `pct < 100`) preservando a razão de mistura entre canais RGB/bicolores.
- Em `btv-ir-mouse-daemon`, nunca disparar `--standby` ao entrar em `/sbin/poweroff`; aplicar sempre `btv-led-ctl --shutdown` conforme `BTV_IR_POWER_ACTION`.
- Em `btv-led-ctl --gpio-rpc`, autentique com `sudo -n true 2>/dev/null || printf '%s\n' '<pw>' | sudo -S -v 2>/dev/null; exec sudo -n ...` para nunca vazar senha no `stdin` JSON-line.

## 4. Ambiente Windows, Finais de Linha & Rede da Box
- **Finais de linha**: todos os arquivos sob `assets/`, `boards/`, `docs/` e `schemas/` DEVEM usar **LF (`\n`)**.
- **Cargo no Windows**: garantir `%USERPROFILE%\.cargo\bin` no `PATH` ou invocar `cargo.exe` pelo caminho completo; usar `PYTHONDONTWRITEBYTECODE=1` em execuções Python.
- **Rede da Box (`192.168.100.44`)**: manter o cabo Ethernet conectado durante testes SSH/OTA e calibração.

## 5. Gate de Verificação & Higiene Git
Antes de qualquer commit, executar e observar aprovação integral de:
1. `btv validate --config btv.example.toml`
2. `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings`
3. `python -B -m unittest discover -s tests/python -v`
4. `bash -n` em scripts POSIX de `scripts/` e `assets/`
5. Remover `__pycache__/`, `.pyc` e temporários em `.btv/` antes de `git commit`; nunca commitar `target/`, `.btv/` ou artefatos de `scratch/`.
