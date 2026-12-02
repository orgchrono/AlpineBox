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

## 2. Física Tri-State + PWM Multi-Janela (`power` / `net` / `all`)

Na placa **XT-MX5_V01** real, apenas **4 pinos GPIO** controlam os LEDs frontais (validado opticamente por câmera em todos os 71 pinos livres seguros; `gpiochip0:0` e `gpiochip2:9` não produzem efeito visual):
- **`gpiochip3:21`** (`GPIO3_C5`, trilho verde compartilhado): aciona o verde do `POWER` (com leve vazamento ótico pelo acrílico até `NET`/`IR` quando em 100%). Com PWM `35%`, mantém o `POWER` verde nítido e libera vermelho puro no `NET`.
- **`gpiochip0:1`** (`GPIO0_A1`, com pull-up interno): canal vermelho do `POWER` (`low` = apagado, `hiz` = vazamento microampère quase invisível ~2%, `high@18` = vermelho fraco visível em standby, `high` = vermelho forte).
- **`gpiochip2:8`** (`GPIO2_B0`, 8 mA): canal verde do `NET`.
- **`gpiochip2:14`** (`GPIO2_B6`, 8 mA): canal vermelho do `NET`.

Cada pino aceita **3 estados elétricos** (`high`, `low`, `hiz`) e opcionalmente **`duty`** (`1..99`% via PWM `time.sleep` a 100 Hz no daemon, 0% CPU em repouso), além do **dimmer global `intensity_pct`** (`5..100%` via `btv leds set --intensity <N>`) que escala proporcionalmente todos os canais ativos preservando a tonalidade.

Tabela-verdade completa multi-janela em [`boards/btv-e9-xt-mx5.toml`](../boards/btv-e9-xt-mx5.toml):

| Grupo (`group`) | Estado (`name`) | Cor Visual (`color`) | `gpiochip3:21` | `gpiochip0:1` | `gpiochip2:8` | `gpiochip2:14` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `power` | `green` | Verde puro | `high@35` | `low` | - | - |
| `power` | `lime` | Lima vivo (verde 35% + vermelho, sem vazamento para Net) | `high@35` | `high` | - | - |
| `power` | `orange` | Laranja (verde 12% + vermelho) | `high@12` | `high` | - | - |
| `power` | `red_weak` | Vermelho fraco visível (standby) | `low` | `high@18` | - | - |
| `power` | `red_strong` | Vermelho forte | `low` | `high` | - | - |
| `power` | `power_off` | Power apagado | `low` | `low` | - | - |
| `net` | `net_green` | Net verde puro (Ethernet OK: 25% PWM 8 mA equilibrado com Power 35% 4 mA) | - | - | `high@25` | `low` |
| `net` | `net_lime` | Net lima (Wi-Fi OK: 18% verde + 55% vermelho em 8 mA) | - | - | `high@18` | `high@55` |
| `net` | `net_orange` | Net laranja (rede degradada: 4% verde + 60% vermelho em 8 mA) | - | - | `high@4` | `high@60` |
| `net` | `net_red_weak` | Net vermelho fraco (14% PWM em 8 mA iguala Power 18%) | - | - | `low` | `high@14` |
| `net` | `net_red_strong` | Net vermelho forte (sem link) | - | - | `low` | `high` |
| `net` | `net_off` | Net apagado | - | - | `low` | `low` |
| `all` | `off` | **Apaga tudo (`all_off`)** | `low` | `low` | `low` | `low` |

Além da lista `[[protected_gpios]]`, o `btv-led-ctl` (`v0.9.4+`) e os serviços OpenRC de boot garantem:
1. Aplica a guarda **`RK322X_CRITICAL_BUS_PINS`** na fronteira do `GpioClient` bloqueando linhas críticas de eMMC (`gpiochip1:22..31`, `gpiochip2:7`), SDMMC (`gpiochip1:16..21`) e UART2 (`gpiochip1:10..11`) mesmo quando o DTB ativo deixa algum pino com `(MUX UNCLAIMED)`.
2. **Sequência limpa de boot nos LEDs (DTB `/rk322x-box-btv.dtb` + `btv-leds-early` -> `btv-performance` -> `btv-boot-ready`)**:
   - Na fase kernel/initramfs (~0–5 s), `gmac/phy-pins` (`MUX 2` hardware EPHY em `gpiochip2:8` e `gpiochip2:14`) acenderia o LED `NET` em lime/verde e o `gpio-leds/working` (`gpiochip3:21`) piscaria em 100%. O DTB customizado `/rk322x-box-btv.dtb` (mantendo `/rk322x-box.dtb` intacto na entrada fallback `Nura_Fusion_Orig` do `/extlinux/extlinux.conf`) declara os 4 pinos no `gpio-leds` com `default-state = "off"` e `linux,default-trigger = "none"`, apagando todos os LEDs já no kernel.
   - Em `sysinit`, `btv-leds-early` grava `booting` em `/run/btv_power_state` e inicia `btv-led-ctl --daemon`, que realiza o handoff atômico (`unbind` de `gpio-leds` seguido imediatamente de `net_off` LOW) em PWM 100 Hz: `POWER` pisca verde calibrado (`35%` PWM, `0:1=low`) e `NET` segue **apagado (`net_off`)** durante todo o carregamento dos drivers e da rede.
   - No runlevel `default` (após `networking`, `NetworkManager`, `sshd` e `btv-ir-remote`), `btv-boot-ready` grava `/run/btv_boot_done` e aciona `btv-led-ctl --online`, acendendo `POWER` verde sólido (`green` no Desktop, `lime` no modo LinuxTV/Kodi) e liberando a leitura real de `NET` (com failsafe `should_auto_finish_boot` em `40 s` / `/run/openrc/started/local` no daemon).

### Máquina de Estados Semântica (`[led_semantics]`) — v0.9.4 Simétrica

Cada janela segue uma escala visual simétrica onde o estado do sistema ou da rede é mapeado para presets físicos de `[[led_states]]`:

| Janela | Papel Semântico | Estado Padrão | Significado Operacional |
| :--- | :--- | :--- | :--- |
| `power` | `booting` | `blink:green` | Pisca verde durante a inicialização |
| `power` | `online` | `green` (`lime` em LinuxTV) | Verde sólido no Desktop (`wake`); Lima no modo LinuxTV/Kodi |
| `power` | `busy` | `lime` | Lima: OTA / tarefa crítica / LinuxTV ativo |
| `power` | `warning` | `orange` | Laranja: alerta térmico (`>= 88°C`, limpa `<= 82°C`) ou erro via `--warning` |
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

### Presets de Comportamento & Controle Power IR (`btv.toml` / `boards/presets/led-behaviors.toml`)

O usuário pode alternar presets completos ou sobrescrever papéis semânticos individuais em `[leds.semantics]`, além de configurar o botão Power do controle IR em `[power]`:

| Preset (`[leds] preset`) | Comportamento |
| :--- | :--- |
| `standard` *(padrão)* | Power (`blink:green` -> `green` -> `lime` -> `orange` -> `red_weak` em standby -> `red_strong` em shutdown) + Net (`net_green` Ethernet / `net_lime` Wi-Fi com blink TX/RX). |
| `cinema` | Remove blink TX/RX mantendo cores contínuas e standby `red_weak`. |
| `stealth` | Apaga Power (`online` e `standby`) e Net em uso normal; acende apenas em `busy`, `warning`, falha de rede ou `shutdown`. |
| `night_dim` | Noturno sem piscadas, intensidade sugerida de `35%` mantendo `standby = red_weak` legível. |
| `diagnostic` | Destaca `busy`, `warning`, `net_degraded` e `net_down` com `blink:`. |

Troca rápida em runtime:
```sh
btv leds preset --list --host 192.168.100.44
btv leds preset cinema --host 192.168.100.44
btv leds preset standard --host 192.168.100.44
```

No controle remoto IR (`btv-ir-mouse-daemon`, `/etc/btv/runtime.env`), `[power]` oferece `button_action`:
- `standby_3tap_poweroff` *(padrão)*: 1 toque alterna `Wake <-> Standby` (HDMI off + LED `standby` = `red_weak` com Net apagado); 3 toques rápidos dentro de `triple_tap_window_ms` (padrão `2500 ms`) aplicam `--shutdown` (`red_strong`) e chamam `/sbin/poweroff`.
- `standby_toggle`: alterna apenas `Wake <-> Standby` sem desligar por 3 toques.
- `poweroff`: desliga imediatamente no primeiro toque (`--shutdown` + `/sbin/poweroff`).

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
btv leds calibrate --host 192.168.100.44 --window net --pins gpiochip2:8,gpiochip2:14 --camera http://192.168.100.50:8080/shot.jpg --apply-board

# 100% automático via câmera descobrindo pinos e cores da janela NET:
btv leds calibrate --host 192.168.100.44 --window net --camera http://192.168.100.50:8080/shot.jpg --apply-board

# Sem câmera com busca binária rápida (O(k log N)) na janela NET:
btv leds calibrate --host 192.168.100.44 --window net --binary --apply-board

# Dimmer global dos LEDs (5..100% mantendo a cor calibrada):
btv leds set --host 192.168.100.44 --power-mode green_pure --intensity 40 --net-mode activity

# Matriz rápida direta manual em gpiochip2:8 + gpiochip2:14 para calibrar Ethernet/Wi-Fi/Laranja/Vermelho:
btv leds calibrate --host 192.168.100.44 --window net --pins gpiochip2:8,gpiochip2:14 --apply-board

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
