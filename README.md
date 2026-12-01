# AlpineBox — Orquestrador SSOT Multiplataforma para TV Box RK322x / BTV E9

Repositório oficial: <https://github.com/orgchrono/AlpineBox>

Refatoração do monolito legado ([`legacy/btv.sh`](legacy/btv.sh)) em uma arquitetura modular, reproduzível e multiplataforma (**Windows, Linux e macOS**):

- **SSOT Declarativo (`boards/`, `profiles/`, `btv.toml`, `sources.toml`)**: uma única fonte de verdade para hardware (GPIO, LEDs, storage, DTB, IR, SARADC), software (pacotes `required` vs `optional`, runlevels OpenRC) e preferências de máquina.
- **JSON Schemas auto-gerados (`schemas/*.schema.json`)**: validação e autocomplete no editor a partir das structs Rust (`btv-schema`).
- **CLI Multiplataforma em Rust (`btv`)**: Discovery (Sherlock SSH), OTA em conexão única, logs, controle/probe seguro de LEDs, monitor serial UART, extrator nativo de DTB Android (`0xd00dfeed`) e orquestração do builder Linux.
- **Assets reais fora de heredocs (`assets/`)**: scripts limpos com correções para navegador, autologin não-root (`su-exec`), D-Bus de sessão, OOM, LEDs sem `/dev/mem` e OpenRC sem conflitos.
- **Camada Linux isolada (`builder/`)**: `Dockerfile` e `build-image.sh` para montar imagens (`fusion`, `armbian`, `libreelec`) no Linux nativo, WSL2 ou Docker.

---

## Estrutura do Projeto

```text
AlpineBox/
├── Cargo.toml                 # Workspace Rust (btv-schema + btv-cli)
├── AGENTS.md                  # Regras SSOT e guardrails de hardware/deploy para agentes
├── .agents/skills/            # Skills on-demand (calibração óptica LED e workflow SSOT/OTA)
├── btv.example.toml           # Modelo de configuração da máquina
├── sources.toml               # Fontes externas e SHA-256
├── boards/                    # SSOT de hardware por placa (TOML) + presets/led-behaviors.toml + rk322x-led-overlays.toml
├── profiles/                  # SSOT de workloads/perfis (TOML)
├── schemas/                   # JSON Schemas exportados via `btv schema export`
├── assets/                    # Arquivos reais injetados na Box
│   ├── usr-local-bin/
│   ├── init.d/
│   ├── etc/
│   └── desktop/
├── docs/                      # Referencias upstream e hardware (`UPSTREAM-REFERENCES.md`, `hardware-btv-e9.md`)
├── tests/python/              # Testes unitarios offline de scripts, Web Hub, LinuxTV e builder
├── crates/
│   ├── btv-schema/            # Parsing, validação e renderização SSOT
│   └── btv-cli/               # Binário CLI multiplataforma (`btv`)
├── builder/                   # Montagem de imagem + `patch-dtb.py` (Linux / WSL2 / Docker)
└── legacy/btv.sh              # Backup preservado do monolito original
```

---

## Como Usar (Windows / Linux / macOS)

1. Clone o repositório e copie `btv.example.toml` para `btv.toml` ajustando `board`, `profiles`, usuário/chave SSH ou modo de LEDs:
   ```sh
   git clone https://github.com/orgchrono/AlpineBox.git
   cd AlpineBox
   ```
2. Compile a CLI:
   ```sh
   cargo build --release
   ```
3. Valide a configuração e gere os schemas:
   ```sh
   btv validate
   btv schema export
   ```
4. Execute a pipeline sequencial determinística na Box via SSH (Preflight -> Stage & Manifest SHA-256 -> Plan Diff -> Backup Snapshot -> Apply -> Verify Gate -> Commit/Rollback):
   ```sh
   btv tui                            # Abre o dashboard TUI interativo (tambem via `btv` sem argumentos)
   btv discover                       # Descobre IP/MAC da TV Box na rede
   btv deploy --plan                  # Mostra diff real contra o manifest na Box sem alterar nada
   btv deploy                         # Pipeline completa com backup, Verify Gate e rollback automatico
   btv deploy --skip-packages         # Deploy relampago (~3s) quando apenas configs/scripts mudaram
   btv ota                            # Aplica apenas o pacote OTA diretamente
   ```
5. Outros comandos úteis:
   ```sh
   btv logs                           # Coleta dmesg, OpenRC, DRM e /tmp/btv-browser.log
   btv test                           # Suite automatizada E2E via SSH (system, desktop, services, leds)
   btv test --suite linuxtv           # Valida CMA, GPU Mali-400, JSON-RPC :8085, Widevine e 10 add-ons LinuxTV
   btv leds status                    # Mostra backend (sysfs / gpio-ioctl) e tabela-verdade [[led_states]]
   btv leds inspect                   # Poda pinmux-pins + debugfs para listar apenas pinos realmente livres
   btv leds electrical-probe          # Sondagem elétrica não destrutiva para priorizar candidatos LED
   btv leds calibrate [--camera URL]  # Calibrador Tri-State interativo ou óptico automático via câmera HTTP/MJPEG
   btv leds state lime                # Aplica estado nomeado (green, lime, orange, red_weak, red_strong, off)
   btv leds semantic warning          # Aplica papel semântico (booting, online, busy, warning, standby, shutdown, night)
   btv leds preset cinema             # Lista ou aplica preset de comportamento (standard, cinema, stealth, night_dim, diagnostic)
   btv leds set --intensity 40        # Dimmer PWM 100 Hz global (5..100%) preservando proporção de cores
   btv leds test-cycle                # Cicla visualmente pelos estados configurados com readback debugfs
   btv leds probe                     # Probe legado seguro via /dev/gpiochip* (ignora pinos USED do kernel)
   btv leds gen-dts                   # Gera Device Tree Overlay btv-leds-overlay.dts
   btv uart --port COM3               # Monitor serial nativo (Windows COMx / Linux /dev/ttyUSBx)
   btv extract-dtb backup_emmc.img    # Extrai DTBs e mapeamento de LEDs/IR no Windows sem dtc
   btv sources list                   # Lista Armbian, Nura/Alpine, LibreELEC e Kodi configurados no SSOT
   btv sources check                  # Testa conectividade HTTP/API com os repositórios upstream
   btv sources fetch --target all     # Baixa e valida por SHA-256 em .btv/cache/
   btv build --target fusion          # Monta imagem via Linux nativo, WSL2 ou Docker
   btv flash                          # Orienta/executa gravação USB Maskrom (rkdeveloptool / usbipd)
   ```

---

## Correções Principais Implementadas

- **Navegador na Box (`btv-autologin`, `btv-start-desktop`, `xinitrc`, `btv-open-url`, `policies.json`)**:
  - Sessão X11 agora sobe como usuário `box` (`su-exec box`), não mais como `root`.
  - Sessão gráfica envolvida em `dbus-run-session`.
  - `/etc/firefox/policies/policies.json` + `MOZ_LEGACY_PROFILES=1` + `MOZ_WEBRENDER=0` + `MOZ_DISABLE_GMP_SANDBOX=1` + `MOZ_DISABLE_CONTENT_SANDBOX=1` garantem renderização por software estável com 1 GB de RAM.
  - `vm.oom_kill_allocating_task=0` e `/dev/shm` de `128M`.
  - Pacotes obrigatórios separados de opcionais (impede falha atômica silenciosa do `apk add`) e fallback automático em `btv-open-url` (`firefox-esr` -> `chromium` -> `netsurf-gtk3` -> `dillo`) com log em `/tmp/btv-browser.log`.
- **LEDs sem `/dev/mem`**:
  - Única fonte de verdade em `boards/*.toml` -> `/etc/btv/leds.conf` + overlay `.dts`.
  - Prioriza `/sys/class/leds/*` (inclusive trigger nativo `netdev` do kernel) e usa `/dev/gpiochip*` ioctl como fallback, sem polling de Device Tree e sem zerar pinos desconhecidos.
- **IR & Segurança**:
  - `btv-ir-mouse-daemon` ignora teclados/mouses USB em `/dev/input/event*` e exige 5s no botão físico para entrar em Maskrom (somente em blocos `MMC`).
  - `btv-web-hub` usa `POST` com token CSRF para ações que alteram estado e resolve links da LAN via `window.location.hostname`.

---

## Adicionando uma Nova Placa ou Perfil

- **Nova placa RK322x**: crie um arquivo em `boards/<minha-placa>.toml` (copie `boards/btv-e9-xt-mx5.toml`), aponte `board = "<minha-placa>"` no `btv.toml` e valide com `btv validate`.
- **Novo perfil de serviços**: crie um arquivo em `profiles/<meu-perfil>.toml`, adicione em `profiles = [...]` no `btv.toml` e aplique com `btv ota`.

---

## Guia Rápido: Do Zero ao Funcionando (Desktop + LinuxTV)

### 1. Inicialização guiada (`btv init`) e segurança

Em vez de copiar arquivos manualmente, gere um `btv.toml` validado (o comando detecta automaticamente `~/.ssh/id_ed25519.pub` / `~/.ssh/id_rsa.pub` quando existir):

```sh
cargo run --release -p btv-cli -- init
# Ou copie manualmente: cp btv.example.toml btv.toml
```

> [!WARNING]
> **Altere as credenciais padrão antes de usar na rede doméstica:** sem chave SSH local, `btv.example.toml` (e `btv init`) usa `ssh_password = "1"` e configura `sudo NOPASSWD` para facilitar testes de bancada. Informe `--ssh-pubkey ~/.ssh/id_ed25519.pub` ou altere as senhas na Box (`passwd box` / `passwd root`).

### 2. Construindo uma imagem completa do zero (`btv build --compress`)

No target `fusion`, o `btv build --target fusion --compress` **já resolve, baixa e valida por SHA-256** a imagem base do Armbian (com fallback automático na API oficial de releases do GitHub quando a tag rolling rotacionar) e o `alpine-minirootfs` armv7 oficial definidos em [`sources.toml`](sources.toml), instala os pacotes via `qemu-arm-static` + `apk`, injeta toda a configuração SSOT, aplica automaticamente os patches no DTB com [`builder/patch-dtb.py`](builder/patch-dtb.py) (habilitando HDMI/GPU Mali-400/IR/MMC/SARADC e silenciando LEDs com `default-state = "off"` + `cma=128M`) e gera a imagem comprimida pronta para gravação:

```sh
cargo run --release -p btv-cli -- sources check
cargo run --release -p btv-cli -- build --target fusion --compress
cargo run --release -p btv-cli -- flash
```

> Use `--runner docker`, `--runner wsl` ou `--runner native` conforme seu sistema. Em builds offline ou com imagem própria, passe `--base-image Armbian_*.img.xz` (para `fusion`/`armbian`) ou `--target libreelec` (usa `[images.libreelec]`).

---

## Fontes Upstream, Imagens Base & Fork

O sistema combina três pilares upstream declarados centralizadamente em [`sources.toml`](sources.toml), propagados para a Box em `/etc/btv/sources.json` e documentados em detalhes em [`docs/UPSTREAM-REFERENCES.md`](docs/UPSTREAM-REFERENCES.md):

- **Armbian (`rk322x-box`)**: fornece U-Boot/SPL, kernel Linux `current-rockchip`, `/lib/modules`, `/lib/firmware`, `rk322x-box.dtb` e overlays `.dtbo` (inclui fallback automático na GitHub Releases API em `[images.armbian]`).
- **Nura (ex-postmarketOS `rockchip-rk322x`) + Alpine Linux (`armv7`)**: base histórica do rootfs OpenRC/Alpine (`edge`), com suporte a chroot/imagem `pmbootstrap` local ou bootstrap autônomo via `alpine-minirootfs`; os temas/ícones `Nura-*` ficam 100% autocontidos em [`assets/desktop/`](assets/desktop/).
- **Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)**: fornece a referência LibreELEC RK322x (target `libreelec`, permissões VPU/RGA/DRM/DMA-Heap) e a pilha **Kodi 21 Omega GBM** + Widevine/repositórios de add-ons (`kodi_omega`, `slyguy`, `castagnait`, `sandmann79`), todos gerenciados via `[kodi]` em [`sources.toml`](sources.toml).

> Consulte [`docs/UPSTREAM-REFERENCES.md`](docs/UPSTREAM-REFERENCES.md) antes de fazer **fork** ou redistribuir: há uma tabela completa de licenças upstream, checklist do que é baixado em cache (`.btv/cache/`) e esclarecimento sobre `libwidevinecdm.so` (nunca incluído no Git).

### 3. Deploy/atualização OTA (`btv deploy`)

Com `profiles = ["base-desktop", "hub-sala", "linuxtv"]`, o comando:

```sh
cargo run --release -p btv-cli -- deploy --host <IP_DA_BOX>
```

executa de forma determinística e com rollback:

- **Compatível mesmo com LinuxTV ativo**: se a Box estiver com o Kodi aberto no momento do deploy, o `btv deploy` alterna temporariamente para Desktop, aplica a atualização, valida o `Verify Gate` (25 checks) e **restaura o modo LinuxTV automaticamente ao final**.
- **Desktop AlpineBox (E16 + Web Hub)**: autologin não-root (`box`), `dbus-run-session`, controle IR (`btv-ir-mouse-daemon`), controlador seguro de LEDs (`btv-led-ctl`), portal local na porta `8080`, menus nativos GTK (`btv-settings-gui`) e fallback de navegador.
- **Boot menu unificado (`extlinux.conf`) + `cma=128M`**: preserva DTB/UUID originais, grava as entradas `AlpineBox_Desktop`, `LinuxTV_Kodi` e `AlpineBox_Recovery` e configura a reserva CMA do kernel configurada no SSOT (`board.boot.cma_mb = 128`) para evitar gargalos no decodificador VPU H.264/DRMPRIME em 720p.
- **LinuxTV (Kodi GBM + Mali-400 + Widevine)**: executa `btv-linuxtv-setup --ensure-only` automaticamente durante o deploy para mapear `/usr/bin/addons -> /usr/lib/kodi/addons`, compilar `libbtv-wvcompat.so` (isolado ao processo do Kodi via `LD_PRELOAD`), baixar `libwidevinecdm.so` ARMv7, configurar interface em PT-BR e instalar os 9 add-ons padrão (**Disney+, Netflix, Amazon VOD, HBO Max, Paramount+, YouTube, Pluto TV, Samsung TV Plus e Plex Live**).

> **Observação para primeiro boot com `cma=128M`:** após um `deploy` que altere o `extlinux.conf`, reinicie a Box uma vez (`ssh box@<IP> sudo reboot`) para o kernel assumir `cma=128M`. Use `--skip-packages` nos deploys seguintes apenas quando editar scripts/configs sem precisar rodar a checagem de pacotes.

### 4. Como usar o LinuxTV e entrar nos streamings

- **Alternar entre Desktop e LinuxTV**:
  - Pelo atalho **LinuxTV** na área de trabalho, pelo Web Hub (`http://box.local:8080`), pelo menu de boot (`extlinux.conf`) ou via CLI na Box:
    ```sh
    sudo btv-mode-switch linuxtv          # Abre Kodi GBM em tty1
    sudo btv-mode-switch --default linuxtv # Define LinuxTV como padrão ao ligar
    ```
  - Para voltar ao Desktop E16 dentro do Kodi, selecione o ícone de energia → **Sair** (`Quit()` nos Favoritos).
- **Login nos serviços pagos** (dentro do Kodi → **Add-ons**):
  - **Disney+ / HBO Max / Paramount+ / Prime Video**: abra o add-on e entre em **Login** / **Configurações** para autenticar via código/conta.
  - **Netflix**: gere o arquivo `NFAuthentication.key` no PC, copie para `/home/box/` (ou compartilhamento USB/SMB) e aponte o arquivo no seletor do add-on.
- **Expectativas realistas no RK3229 (1 GB RAM)**:
  - **DRM Widevine L3**: os serviços pagos operam com chave L3 (resolução limitada a SD / até 720p conforme a política de cada plataforma; `inputstream.adaptive` já vem limitado a `720p`).
  - **Tempo de arranque**: na inicialização fria do Kodi, os serviços Python em segundo plano (Netflix, Amazon VOD, YouTube e SlyGuy) levam cerca de ~2,5 minutos para concluir a carga no processador quad-core de 1,2 GHz; a primeira abertura de um add-on SlyGuy leva ~16s e as navegações em cache ~4s.

### 5. CI e Releases pré-compilados (`.github/workflows/`)

- [`ci.yml`](.github/workflows/ci.yml): valida `btv validate`, `cargo test --workspace`, `cargo clippy -- -D warnings`, sincronismo dos `schemas/*.schema.json`, testes unitários Python e sintaxe de `builder/*.sh` e `builder/patch-dtb.py` a cada push/PR em `main`.
- [`release.yml`](.github/workflows/release.yml): compila e publica binários estáticos/nativos (`btv-linux-x86_64`, `btv-windows-x86_64.exe`, `btv-macos-aarch64`) com `.sha256` em tags `v*`.
