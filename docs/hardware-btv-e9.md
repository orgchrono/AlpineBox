# Hardware BTV E9 / R29 (XT-MX5_V01 — RK3229)

Documento de referência gerado a partir da inspeção real da placa em operação (`Linux 6.18.55-current-rockchip armv7l`) e dos overlays em `/boot/dtb/overlay/rk322x-led-conf*.dtbo`.

---

## 1. Pinos Protegidos (`protected_gpios`)

Estes pinos **nunca** devem ser manipulados pelo controlador ou calibrador de LEDs:

| Chip / Linha | Pino RK | Função / Consumer | Motivo |
| :--- | :--- | :--- | :--- |
| `gpiochip1:3` | `GPIO1_A3` | `spk-en` | Amplificador de áudio |
| `gpiochip1:11` | `GPIO1_B3` | `110b0030.rockchip-ir-receiver` | Receptor IR (NEC) |
| `gpiochip1:17` | `GPIO1_C1` | `cd` (`30000000.mmc`) | Detecção do leitor SD |
| `gpiochip2:11` | `GPIO2_B3` | `vdd-hdmi-phy-regulator` (`led-conf7`) | Alimentação do PHY HDMI (`active_low`) |
| `gpiochip2:26` | `GPIO2_D2` | `reset` (SDIO / Wi-Fi) | Reset do controlador Wi-Fi |
| `gpiochip3:20` | `GPIO3_C4` | `vcc-host-regulator` | Alimentação 5V das portas USB Host |
| `gpiochip3:22` | `GPIO3_C6` | `vcc-otg-regulator` | Alimentação 5V da porta USB OTG |
| `gpiochip3:25` | `GPIO3_D1` | `reset-key` | Botão físico Reset/Maskrom |

Além disso, qualquer pino com `mux_owner != (MUX UNCLAIMED)` em `/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins` (HDMI I2C/HPD/CEC, I2S, UART2 `ttyS2`, SDMMC, SDIO, PWM1/PWM2, SPDIF) é **podado automaticamente** na Fase 0.

---

## 2. Física Tri-State Multi-Janela (`power` / `net` / `all`)

Em placas RK3229 com LEDs bicolores ou resistores/pull-ups internos (`pinconf-pins`), o probe legado de 4 papéis binários (`po`/`ps`/`nl`/`ne`) é insuficiente porque um único par de pinos gera cores intermediárias (incluindo Hi-Z), além de estados explícitos de desligamento por janela (`power_off`, `net_off`) e de desligamento total (`off` / `all_off`).

Cada pino possui **3 estados elétricos**:
- **`high`** (`Output HIGH`): empurra nível 3.3 V.
- **`low`** (`Output LOW`): puxa nível 0 V / drena corrente forte (4–8 mA).
- **`hiz`** (`Input / Alta Impedância`): libera o pino para flutuar com o pull interno/externo (~pull-up/pull-down fraco), deixando diodos vermelhos ($V_f \approx 1.8\text{V}$) parcialmente acesos.

Tabela-verdade completa multi-janela em [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml):

| Grupo (`group`) | Estado (`name`) | Cor Visual (`color`) | `gpiochip3:21` | `gpiochip0:0` | `gpiochip2:9` | `gpiochip2:14` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `power` | `green` | Verde puro | `high` | `high` | - | - |
| `power` | `lime` | Lima (verde + vermelho fraco) | `high` | `hiz` | - | - |
| `power` | `orange` | Laranja (verde + vermelho forte) | `high` | `low` | - | - |
| `power` | `red_weak` | Vermelho fraco | `low` | `hiz` | - | - |
| `power` | `red_strong` | Vermelho forte | `low` | `low` | - | - |
| `power` | `power_off` | Power apagado | `low` | `high` | - | - |
| `net` | `net_green` | Net verde puro | - | - | `high` | `low` |
| `net` | `net_orange` | Net laranja | - | - | `high` | `high` |
| `net` | `net_red_strong` | Net vermelho forte | - | - | `low` | `high` |
| `net` | `net_off` | Net apagado | - | - | `low` | `low` |
| `all` | `off` | **Apaga tudo (`all_off`)** | `low` | `high` | `low` | `low` |

Além da lista `[[protected_gpios]]`, o `btv-led-ctl` aplica a guarda de barramento **`RK322X_CRITICAL_BUS_PINS`** na fronteira do `GpioClient` bloqueando linhas críticas de eMMC (`gpiochip1:22..31`, `gpiochip2:7`), SDMMC (`gpiochip1:16..21`) e UART2 (`gpiochip1:10..11`) mesmo quando o DTB ativo deixa algum pino com `(MUX UNCLAIMED)`.

---

## 3. Ferramentas Determinísticas (`btv`)

### Inspecionar pinos disponíveis com poda via `pinmux-pins` e barramento
```sh
btv leds inspect --host 192.168.100.44
```

### Aplicar ou testar estados por janela ou global
```sh
btv leds state lime --host 192.168.100.44
btv leds state net_orange --host 192.168.100.44
btv leds state off --host 192.168.100.44
btv leds test-cycle --host 192.168.100.44 --delay 1.5 --group all
```

### Calibrar e gravar automaticamente no SSOT (`boards/<placa>.toml`)
```sh
btv leds calibrate --host 192.168.100.44 --apply-board
```
Executa o pipeline Tri-State em 4 etapas:
1. **Etapa 0–1 (Poda + Baseline)**: remove `protected_gpios`, `RK322X_CRITICAL_BUS_PINS` e pinos com `mux_owner`/`driver`; registra o estado inicial visual das janelas `power` e `net`.
2. **Etapa 2 (Isolamento Tri-State individual)**: testa `hiz -> low -> high` com leitura ao vivo em `debugfs` e gramática multi-janela (`p=<cor>`, `n=<cor>`, `p=<cor> n=<cor>`, `x` para **apagar tudo**, `.` sem mudança, `r` repetir, `u` voltar).
3. **Etapa 3 (Matrizes por janela + verificação All-Off)**: percorre as combinações Tri-State de cada janela descoberta e confirma o apagamento total (`off` / `all_off`).
4. **Etapa 4 (Síntese e gravação no SSOT)**: salva `/tmp/btv-led-calibration.json`, sintetiza as receitas mais limpas evitando `hiz` quando há acionamento ativo equivalente e, com `--apply-board` (ou `btv leds import <arquivo.json>`), valida via `btv-schema` e grava diretamente em `boards/<placa>.toml`.

### Executar bateria automatizada E2E via SSH
```sh
btv test --host 192.168.100.44
```
Valida `system`, `desktop` (Xorg/E16/Firefox sem `root`), `services` (`btv-web-hub`, `btv-ir-remote`, HDMI) e `leds` (readback elétrico em `/sys/kernel/debug/gpio` + verificação de `protected_gpios`).
