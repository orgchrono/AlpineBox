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

Além da lista `[[protected_gpios]]`, o `btv-led-ctl` v0.8.0:
1. Aplica a guarda **`RK322X_CRITICAL_BUS_PINS`** na fronteira do `GpioClient` bloqueando linhas críticas de eMMC (`gpiochip1:22..31`, `gpiochip2:7`), SDMMC (`gpiochip1:16..21`) e UART2 (`gpiochip1:10..11`) mesmo quando o DTB ativo deixa algum pino com `(MUX UNCLAIMED)`.
2. Desvincula automaticamente o driver genérico `gpio-leds` (`/sys/class/leds/working` com trigger `[timer]`) via `/sys/bus/platform/drivers/leds-gpio/unbind` quando não há overlay `btv:*` ativo, impedindo que o LED Power fique piscando verde fora de hora.

### Máquina de Estados Semântica (`[led_semantics]`) — v0.8.0 Simétrica

Cada janela segue uma escala visual simétrica onde o estado do sistema ou da rede é mapeado para presets físicos de `[[led_states]]`:

| Janela | Papel Semântico | Estado Padrão | Significado Operacional |
| :--- | :--- | :--- | :--- |
| `power` | `booting` | `blink:green` | Pisca verde durante a inicialização |
| `power` | `online` | `green` | Verde sólido: sistema pronto (`wake`) |
| `power` | `busy` | `lime` | Lima: OTA / tarefa crítica em andamento |
| `power` | `warning` | `orange` | Laranja: alerta térmico (`>= 80°C`, limpa `<= 75°C`) ou erro via `--warning` |
| `power` | `standby` | `red_weak` | Vermelho fraco: soft-standby (controle IR) |
| `power` | `shutdown` | `red_strong` | Vermelho forte ao desligar serviço |
| `all` | `night` | `off` (`all_off`) | Apaga Power e Net completamente |
| `net` | `net_eth_idle` | `net_green` | Cabo Ethernet com IPv4 + rota default, ocioso |
| `net` | `net_eth_txrx` | `blink:net_green` | Cabo Ethernet com IPv4 + rota default em tráfego ativo |
| `net` | `net_wifi_idle` | `net_lime` | Wi-Fi com IPv4 + rota default, ocioso (fallback `net_green` se `net_lime` não estiver calibrado) |
| `net` | `net_wifi_txrx` | `blink:net_lime` | Wi-Fi com IPv4 + rota default em tráfego ativo |
| `net` | `net_degraded` | `net_orange` | Link físico ativo sem IPv4 válido ou sem rota default |
| `net` | `net_down` | `net_red_strong` | Cabo/Wi-Fi desconectado (sem carrier) |
| `net` | `net_off` | `net_off` | Janela Net apagada |

---

## 3. Ferramentas Determinísticas (`btv`)

### Inspecionar pinos disponíveis com poda via `pinmux-pins` e barramento
```sh
btv leds inspect --host 192.168.100.44
```

### Aplicar estados físicos ou papéis semânticos
```sh
btv leds state lime --host 192.168.100.44
btv leds semantic busy --host 192.168.100.44
btv leds semantic warning --host 192.168.100.44
btv leds semantic online --host 192.168.100.44
btv leds semantic night --host 192.168.100.44
btv leds test-cycle --host 192.168.100.44 --delay 1.5 --group all
```

### Sondagem elétrica de GPIOs (pré-triagem sem câmera)
```sh
btv leds electrical-probe --host 192.168.100.44
```
Executa leitura não destrutiva `HIGH -> Hi-Z -> read` e `LOW -> Hi-Z -> read` nos candidatos seguros via `ioctl`, pontuando pinos com carga elétrica/pull real antes de testar visualmente.

### Calibrar janela específica (`--window net`), busca binária (`--binary`) ou visão por câmera HTTP (`--camera`)
```sh
# 100% automático via câmera HTTP/MJPEG (ex.: Android IP Webcam) direto na janela NET:
btv leds calibrate --host 192.168.100.44 --window net --pins gpiochip2:9,gpiochip2:14 --camera http://192.168.100.50:8080/shot.jpg --apply-board

# 100% automático via câmera descobrindo pinos e cores da janela NET:
btv leds calibrate --host 192.168.100.44 --window net --camera http://192.168.100.50:8080/shot.jpg --apply-board

# Sem câmera com busca binária rápida (O(k log N)) na janela NET:
btv leds calibrate --host 192.168.100.44 --window net --binary --apply-board

# Matriz rápida direta manual em gpiochip2:9 + gpiochip2:14 para calibrar Ethernet/Wi-Fi/Laranja/Vermelho:
btv leds calibrate --host 192.168.100.44 --window net --pins gpiochip2:9,gpiochip2:14 --apply-board

# Varredura apenas dos candidatos na janela NET (caso o LED de rede use outro pino como gpiochip2:8):
btv leds calibrate --host 192.168.100.44 --window net --apply-board

# Calibração completa Power + Net + All-Off:
btv leds calibrate --host 192.168.100.44 --apply-board
```
Executa o pipeline Tri-State em 4 etapas:
1. **Etapa 0–1 (Unbind + Poda + Baseline)**: libera `working` se ativo, remove `protected_gpios`, `RK322X_CRITICAL_BUS_PINS` e pinos com `mux_owner`/`driver`; registra o estado inicial visual das janelas `power` e `net`.
2. **Etapa 2 (Isolamento Tri-State + Confirmação)**: testa `hiz -> low -> high` com leitura ao vivo em `debugfs`, aceita `p=<cor>`, `n=<cor>`, `x` (**apagar tudo**), `.` (sem mudança), **`c`/`d` (comparação A/B revertendo 1.2s ao estado anterior)** e pede confirmação com feedback explícito para toda seleção não vazia (`Enter/s` confirma, `c` compara, `n` cancela e reverte).
3. **Etapa 3 (Matrizes + All-Off + Cobertura Semântica + Replay Visual)**: percorre as combinações Tri-State de cada janela, confirma `all_off`, exibe a cobertura de `[led_semantics]` e reproduz cada estado para confirmação final.
4. **Etapa 4 (Síntese e gravação no SSOT)**: salva `/tmp/btv-led-calibration.json`, escolhe as receitas mais limpas sem `hiz` quando há opção ativa equivalente e, com `--apply-board` (ou `btv leds import <arquivo.json>`), valida via `btv-schema` e grava diretamente em `boards/<placa>.toml`.

### Executar bateria automatizada E2E via SSH
```sh
btv test --host 192.168.100.44
```
Valida `system`, `desktop` (Xorg/E16/Firefox sem `root`), `services` (`btv-web-hub`, `btv-ir-remote`, HDMI) e `leds` (readback elétrico em `/sys/kernel/debug/gpio` + verificação de `protected_gpios`).
