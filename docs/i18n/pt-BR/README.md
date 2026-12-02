# AlpineBox — Guia do Usuário (Português - Brasil)

> Idioma: [English](../../../README.md) · **Português (Brasil)** · [Español](../es/README.md)

O **AlpineBox** transforma TV Boxes Rockchip RK322x (validado na **BTV E9 / R29 `XT-MX5_V01`** e modelado via SSOT para **A95X R1**, **MXQ 4K** e **RK3229 XMS6**) em um sistema **Dual-Mode gravado diretamente na eMMC** (sem cartão SD após a gravação inicial):

- **AlpineBox Desktop (`E16 + Web Hub :8080`)**: área de trabalho leve com navegador, portal web local na porta `8080`, controle remoto IR (mouse + Power em 3 estados) e LEDs PWM calibrados opticamente.
- **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)**: interface de TV em tela cheia com decodificação por hardware (`rkvdec` / `hantro` / `rockchip-rga`) + fallback automático para CPU quad-core sem travamentos, GPU Mali-400 até `500 MHz` (`simple_ondemand` `50 ms`), cache de leitura antecipada de `40 MiB`, saída HDMI inteligente (`1080p60` nativo em TVs / `720p60` automático em placas de captura Blackmagic `BMD HDMI` no OBS), áudio `48 kHz` ALSA sem ruído no OBS e suporte a **Disney+**, **Netflix**, **Prime Video**, **HBO Max**, **Paramount+** e **YouTube**.

---

## 1. Instalação Limpa Direto na eMMC (Sem Cartão SD)

Todo o sistema vai direto para a memória interna **eMMC** via USB Maskrom (`rkdeveloptool`):

```sh
# 1. Gere e valide sua configuracao local (btv.toml)
cargo run --release -p btv-cli -- init
cargo run --release -p btv-cli -- validate

# 2. Verifique fontes e compile a imagem comprimida Dual-Mode
cargo run --release -p btv-cli -- sources check
cargo run --release -p btv-cli -- build --target fusion --compress

# 3. Grave diretamente na eMMC via cabo USB-A Macho-Macho na porta OTG
cargo run --release -p btv-cli -- flash
```

No Windows, o comando `btv flash` detecta ou orienta automaticamente o anexo USB via **WSL2 (`usbipd-win`)** ou aplicativo nativo **RKDevTool** (`VID 2207 / PID 320b`). Veja detalhes completos em [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Desempenho Máximo (`1080p60` na TV, `720p60` no OBS)

- **Smart TVs / Monitores Full HD (`1080p60`)**: o `btv-linuxtv-init` lê o EDID do conector DRM e ativa `1920x1080 @ 60 Hz` automaticamente.
- **Captura no OBS (Blackmagic `BMD HDMI` antiga)**: placas antigas limitam o clock DTD a `74250 kHz` (recebem tela preta em `1080p60`); por isso a Box detecta automaticamente `BMD` / `HXA` e entrega `1280x720 @ 60 Hz` cristalino com áudio `48 kHz`. Caso queira forçar `1080p30` ou `1080p60`, basta ajustar `[display].kodi_hdmi_profile` no `btv.toml` (ou `BTV_HDMI_MODE` em `/etc/btv/runtime.env`).
- **Fluidez sem engasgos**:
  - CPU a `1.2 GHz` (`schedutil` / fallback `ondemand`), Mali-400 a `500 MHz` (`simple_ondemand` `50 ms`), `ionice -c 2 -n 0 nice -n -5` no Kodi, reserva `cma=128M` e cache de streaming de `40 MiB` (`readfactor 6.0`, blocos de `128 KB`).
  - Se um vídeo usar codec ou perfil não suportado pelo bloco VPU (`rkvdec`/`hantro`), o player recai de forma transparente para decodificação CPU multi-thread sem congelar o vídeo.

---

## 3. Alternando entre LinuxTV e Desktop & Streamings

- **Atalhos de troca rápida (~3 s):**
  - Na Box: clique em **LinuxTV** na área de trabalho, use o **Web Hub** (`http://box.local:8080`) ou rode `sudo btv-mode-switch linuxtv` / `sudo btv-mode-switch desktop`.
  - No Kodi: selecione **Voltar ao Desktop** na barra superior.
- **Suas contas de Disney+ e Netflix ficam protegidas:** atualizações OTA (`btv deploy --host <IP> --skip-packages`) preservam integralmente os bancos de sessão e tokens de login.
- **Idiomas, miniaturas e Kodi Account Hub em 3 Trilhas (`skin.alpinebox` rev 9):** suporte nativo em **Português (Brasil)**, **English** e **Español** via SSOT `[desktop].locale` (`pt_BR.UTF-8`, `en_US.UTF-8`, `es_ES.UTF-8`), cards adaptativos sem cortes no Wall `500`, QR Code automático offline nos diálogos de ativação (`google.com/device`, `key.requirement`, Disney+, Max, etc.) e Gestor de Contas na TV e em `http://box.local:8080/accounts` com assistente Google/YouTube API v3 (upload `client_secret_*.json`), **YouTube Livre (Sem API)**, importação automática de e-mail já conectado e upload de `NFAuthenticationKey.key` (Netflix).

---

## 4. LEDs Frontais, Botão Power & Correção do LED NET no Boot Frio

- **Semântica padrão (`[leds]` `standard`):**
  - `POWER`: pisca verde no boot (`35%` PWM sem vazar luz para o acrílico do NET), verde sólido no Desktop, **lima vivo** no LinuxTV, laranja em alerta térmico (`>= 88 °C`), vermelho fraco visível em standby e vermelho forte no desligamento.
  - `NET`: apagado durante todo o boot (`net_off`); depois indica Ethernet (verde), Wi-Fi (lima), link sem IP/rota (laranja) ou sem cabo/link (vermelho).
- **Botão Power do controle IR:**
  - **1 toque**: alterna **Standby ↔ Acordado** (apaga/acende HDMI e alterna LED).
  - **3 toques rápidos** (dentro de `2,5 s`): aciona LED vermelho forte (`--shutdown`) e desliga o sistema.
- **Capturar botões extras do controle IR (TV, Cinema, Mouse, Engrenagem, 3 risquinhos):**
  ```sh
  sudo python3 /usr/local/bin/btv-ir-mouse-daemon --capture
  ```
- **Silenciando o LED verde forte do `NET` ao ligar na tomada (U-Boot FIT):** consulte o procedimento com backup obrigatório dos 4 MB iniciais de `/dev/mmcblk2` em [**Hardware BTV E9 (EN)**](../../hardware-btv-e9.md).

---

## 5. Guias Técnicos Completos (Inglês — SSOT)

- [`README.md`](../../../README.md) — Visão geral e referência rápida CLI
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) — Esquemas SSOT (`boards/`, `profiles/`, `sources.toml`)
- [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) — VPU, Mali-400, EDID/OBS, áudio 48 kHz e i18n
- [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) — GPIOs protegidos, LEDs Tri-State PWM e patch U-Boot FIT
- [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md) — Gravação eMMC Maskrom e deploy OTA
