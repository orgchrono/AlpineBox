# LinuxBox — Guia do Usuário (Português - Brasil)

> Idioma: [English](../../../README.md) · **Português (Brasil)** · [Español](../es/README.md)

O **LinuxBox** (<https://github.com/orgchrono/LinuxBox>) transforma TV Boxes Rockchip RK3228A / RK3228B / RK3229 em um sistema modular gravado diretamente na memória **eMMC interna** (zero cartão microSD após o flash inicial):

- **Validado em hardware:** **BTV E9**, **BTV E9+**, **R29 (`XT-MX5_V01`)**.
- **Perfis SSOT incluídos:** **A95X R1 / Nexbox**, **MXQ 4K / MXQ Pro / V88 Mars (`R329Q`)**, **XMS6 / H96 Mini**, além dos starters ARM64 **`rk3318-box`**, **`h616-tvbox`** e **`amlogic-s905x3`**.
- **Família compatível via `linuxbox board match` / `board probe`:** **MXQ Pro 4K (`R329Q_V2/V3`)**, **Scishion V88 / Piano / Pro**, **TX2 / TX2-R2**, **T95D / T95Z / T95K**, **Mini M8S (RK3229)**, **Beelink X2**, **MK809V**, **Q+ / Q-Box (RK3229)**, **Sunvell R69**, **XT-MX4N / R28** e placas Multi-ARM — veja [**Dispositivos Compatíveis (EN)**](../../COMPATIBLE-DEVICES.md).

Com pipeline de **rootfs em 3 camadas** (`minirootfs` -> `core-rootfs` -> `tv-rootfs` / `pc-rootfs`), você escolhe a edição exata em [`editions/*.toml`](../../../editions/):

- **`LinuxBox Fusion` *(Padrão)*:** inicia direto no **LinuxTV (`Kodi 21 Omega GBM + VPU Hardware + Mali-400`)** e alterna em ~3 s para o **PCBox (`E16 + Web Hub :8080`)** sob demanda, economizando RAM e espaço numa única partição eMMC.
- **`LinuxBox TV` (~285 MB RAM):** appliance dedicado só ao **LinuxTV** (Kodi + streaming + Web Hub + Accounts), sem X11/E16.
- **`PCBox` (~210 MB RAM):** estação leve de desktop (E16 + Tint2 + navegador + Web Hub), sem Kodi.
- **`LinuxBox Core` (~75 MB RAM):** base headless OpenRC ultraleve para servidores, NAS, impressão/AirPlay ou IoT.
- **`LinuxBox LibreELEC` (~300 MB RAM):** imagem LibreELEC RK322x com DTB, controle IR e calibração LED do projeto.

---

## 1. Instalação Limpa Direto na eMMC (Sem Cartão SD)

```sh
# 1. Gere e valide sua configuracao local (linuxbox.toml)
cargo run --release -p linuxbox-cli -- init --edition fusion --board btv-e9-xt-mx5
cargo run --release -p linuxbox-cli -- validate

# 2. Verifique fontes e compile a imagem comprimida em 3 camadas
cargo run --release -p linuxbox-cli -- sources check
cargo run --release -p linuxbox-cli -- build --target fusion --compress

# 3. Grave diretamente na eMMC via cabo USB-A Macho-Macho na porta OTG
cargo run --release -p linuxbox-cli -- flash
```

No Windows, `linuxbox flash` integra **WSL2 (`usbipd-win`) + `rkdeveloptool` (`db` -> `wl 0x0` -> `rd`)** (`VID 2207 / PID 320b`) ou **RKDevTool**. Detalhes completos em [**Flashing & Pipeline (EN)**](../../flashing-and-pipeline.md).

---

## 2. Desempenho Máximo (`1080p60` na TV, `720p60` no OBS)

- **Smart TVs / Monitores (`1080p60`):** `linuxtv-init` lê o EDID DRM e ativa `1920x1080 @ 60 Hz` automaticamente quando o pixel clock DTD passa de `75000 kHz`.
- **Captura no OBS (Blackmagic `BMD HDMI` antiga):** detectando `BMD` / `HXA` ou `pclk <= 75000 kHz`, entrega `1280x720 @ 60 Hz` cristalino com áudio ALSA HDMI travado em **`48000 Hz`** (`pulseaudio` encerrado no modo LinuxTV).
- **Zero engasgos e baixo uso de RAM:** remoção de daemons desnecessários (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`), `zram` `lz4` (`384 MiB`), reserva `cma=128M`, CPU a `1.2 GHz` (`schedutil` / fallback `ondemand`), GPU Mali-400 em `simple_ondemand` (`50 ms` até `500 MHz`), VPU V4L2-Request isolado (`/usr/local/lib/linuxbox-ffmpeg-v4l2request`) + fallback CPU automático e cache de `40 MiB`.

---

## 3. LinuxTV como Padrão, Acesso ao PCBox & Streamings

- **Abrindo o PCBox pelo LinuxTV (~3 s):**
  - Na tela inicial ou menu Energia do Kodi (`skin.linuxbox`): selecione **Abrir PCBox (Desktop E16)** / **PCBox (Desktop)**.
  - No controle IR (`remotes/btv-e9-nec.toml`): pressione **Mouse** (`BTN_MOUSE` / `KEY_F6`) no LinuxTV para abrir o PCBox, e **TV** (`KEY_TV`) ou **Filme/Cinema** (`KEY_VIDEO`) no PCBox para voltar ao LinuxTV.
  - Via **Web Hub** (`http://box.local:8080`) ou SSH (`sudo mode-switch pcbox` / `sudo mode-switch linuxtv`).
- **Suas contas ficam preservadas:** atualizações OTA (`linuxbox deploy --host <IP> --skip-packages`) mantêm intactos os bancos de **Disney+**, **Netflix** e **YouTube**.
- **Idiomas e Kodi Account Router (`service.linuxbox.accounts` + `plugin.video.linuxbox.ytfree`):** tradução nativa em **Português (Brasil)**, **English** e **Español**, QR Code offline automático em ativações (`LinuxBoxQR.*`), assistente Google/YouTube API v3 (`http://box.local:8080/accounts#google`, interceptando `key.requirement`), **YouTube Livre (Sem API)**, cofre `~/.config/linuxbox/accounts.json` e upload de `NFAuthenticationKey.key` (Netflix).

---

## 4. LEDs Frontais, Controle IR Dual-Mode & Ferramentas `linuxbox`

- **LEDs PWM (`led-ctl`, 100 Hz sleep + dimmer gamma 2.0):** `POWER` pisca verde no boot, fica verde no PCBox, **lima vivo** no LinuxTV, laranja em alerta térmico (`>= 88 °C`), vermelho fraco em standby e vermelho forte no shutdown; `NET` permanece apagado no boot (`U-Boot FIT --uboot-fdt`) e indica Ethernet (verde), Wi-Fi (lima), degradado (laranja) ou desconectado (vermelho).
- **Botão Power IR:** 1 toque alterna **Standby ↔ Acordado**; 3 toques dentro de `3,0 s` (`3000 ms`) executam `led-ctl --shutdown` + `/sbin/poweroff`.
- **Mapeador Dinâmico IR 1-para-1 no Kodi & Modo Desenvolvedor (`/dev`):** pelo menu rápido/energia do Kodi (**Mapear Controle IR** / **Modo Desenvolvedor**) ou em `http://<IP_DA_BOX>:8080/dev`, escolha qualquer função e aperte 1 botão do controle remoto (`ir-mouse-daemon` via `/dev/lirc0` grava em `/etc/linuxbox/ir-overrides.json` sem reiniciar e protege setas, OK, Voltar e Apagar), com Monitor IR ao vivo e logs sanitizados.
- **Comandos úteis da CLI:**
  - `linuxbox board match --host <IP>` / `linuxbox board probe --host <IP> --out boards/nova-placa.toml` — sonda Multi-ARM (`hw-probe`) com ranqueamento automático e poda segura de GPIOs.
  - `linuxbox dev status|enable|disable|export-remote --host <IP>` — gerencia Modo Desenvolvedor e exporta `remotes/*.toml`.
  - `linuxbox ir capture --host <IP> --out remotes/meu-controle.toml` — captura teclas NEC novas e gera dual-mode `linuxtv`/`pcbox`.
  - `linuxbox screen --mode kodi --host <IP> --out .linuxbox/tela.png` — captura screenshot live da Box (Kodi/DRM/X11/OBS).

---

## 5. Documentação Técnica Completa

- [`README.md`](../../../README.md) · [`CHANGELOG.md`](../../../CHANGELOG.md) — Visão geral, releases e referência CLI `linuxbox`
- [`docs/ABOUT.md`](../../ABOUT.md) — Blueprint arquitetural, comunicação ARM e otimização de RAM
- [`CONTRIBUTING.md`](../../../CONTRIBUTING.md) · [`docs/ROADMAP.md`](../../ROADMAP.md) — Como contribuir e próximos passos
- [`docs/architecture-ssot.md`](../../architecture-ssot.md) · [`docs/linuxtv-kodi-vpu.md`](../../linuxtv-kodi-vpu.md) · [`docs/hardware-btv-e9.md`](../../hardware-btv-e9.md) · [`docs/flashing-and-pipeline.md`](../../flashing-and-pipeline.md)
