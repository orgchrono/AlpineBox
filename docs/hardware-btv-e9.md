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

## 2. Física Tri-State das 5 Cores de LED (`high` / `low` / `hiz`)

Em placas RK3229 com LED bicolor ou resistor/pull-up interno (`pinconf-pins`), cada pino possui **3 estados elétricos**:
- **`high`** (`Output HIGH`): empurra nível 3.3 V.
- **`low`** (`Output LOW`): puxa nível 0 V / drena corrente forte (4–8 mA).
- **`hiz`** (`Input / Alta Impedância`): libera o pino para flutuar com o pull interno/externo (~pulldown/pullup fraco), deixando diodos vermelhos ($V_f \approx 1.8\text{V}$) parcialmente acesos.

Tabela-verdade base em [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml):

| Estado (`[[led_states]]`) | Cor Visual Esperada | `gpiochip3:21` | `gpiochip0:0` |
| :--- | :--- | :--- | :--- |
| `green` | Verde puro | `high` | `high` |
| `lime` | Lima (verde + vermelho fraco) | `high` | `hiz` |
| `orange` | Laranja (verde + vermelho forte) | `high` | `low` |
| `red_weak` | Vermelho fraco | `low` | `hiz` |
| `red_strong` | Vermelho forte | `low` | `low` |
| `off` | Apagado | `low` | `high` |

---

## 3. Ferramentas Determinísticas (`btv`)

### Inspecionar pinos disponíveis com poda via `pinmux-pins`
```sh
btv leds inspect --host 192.168.100.44
```

### Aplicar ou testar um estado da tabela-verdade
```sh
btv leds state lime --host 192.168.100.44
btv leds test-cycle --host 192.168.100.44 --delay 1.5
```

### Calibrar interativamente a tabela-verdade completa na placa física
```sh
btv leds calibrate --host 192.168.100.44
```
Executa as 4 fases determinísticas (poda pelo kernel -> hipóteses `rk322x-led-conf*` -> isolamento `hiz`/`low`/`high` -> tabela-verdade podada sobre os pinos ativos) e imprime o bloco `[[led_states]]` pronto para colar em `boards/btv-e9-xt-mx5.toml`.

### Executar bateria automatizada E2E via SSH
```sh
btv test --host 192.168.100.44
```
Valida `system`, `desktop` (Xorg/E16/Firefox sem `root`), `services` (`btv-web-hub`, `btv-ir-remote`, HDMI) e `leds` (readback elétrico em `/sys/kernel/debug/gpio` + verificação de `protected_gpios`).
