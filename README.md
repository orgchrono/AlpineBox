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
├── docs/                      # Mapeamento de pinmux, GPIO e guia de testes (`hardware-btv-e9.md`)
├── tests/python/              # Testes unitarios offline de btv-led-ctl e btv-web-hub
├── crates/
│   ├── btv-schema/            # Parsing, validação e renderização SSOT
│   └── btv-cli/               # Binário CLI multiplataforma (`btv`)
├── builder/                   # Montagem de imagem (Linux / WSL2 / Docker)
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
