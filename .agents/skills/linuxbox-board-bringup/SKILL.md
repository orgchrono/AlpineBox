---
name: linuxbox-board-bringup
description: >-
  Guides bringing up a new TV Box or SBC in LinuxBox SSOT: non-destructive SSH
  hardware probing (`linuxbox board probe`), safe GPIO pruning, optical LED
  calibration, NEC IR remote scancode capture (`linuxbox ir capture`), and SSOT
  validation before adding `boards/<id>.toml` and `remotes/<id>.toml`.
---

# Bring-Up de Nova Placa Multi-ARM, Developer Mode & Mapeamento IR (LinuxBox)

Use esta skill ao portar uma nova TV Box ou SBC **ARMv7 / ARM64** (Rockchip `RK322x`/`RK33xx`/`RK35xx`, Allwinner `H3`/`H6`/`H616`/`H618`, Amlogic `S905*`, Broadcom) para o ecossistema LinuxBox com **zero hardcode**.

## Passo 1 — Auto-Matching & Hardware Scaffold Seguro via SSH
Com a Box ligada na rede (Armbian/Linux ou base inicial):
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml board list
cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<board-id>.toml
```
Quando `/usr/local/bin/hw-probe` estiver instalado na Box (OTA/Developer Mode), `board probe` e `board match` consomem a sonda intra-box completa (DT `compatible`, SoC/arch, RAM, storage `emmc`/`sd`, MAC OUI, SDIO Wi-Fi VID:PID, GPU/VPU V4L2, `/dev/lirc*` e `led-ctl --inspect-json` com `[[protected_gpios]]`), ranqueando perfis existentes (`btv-e9-xt-mx5`, `rk3318-box`, `h616-tvbox`, `amlogic-s905x3`).

## Passo 2 — Ajustar `boards/<board-id>.toml`
1. Revise `id`, `name`, `soc`, `arch` (`armv7` ou `aarch64`), `ram_mb`, `mac_oui`, `dtb_hints`, `[storage]` (offsets eMMC/SD da família), `[boot]` (`dtb`, `fallback_dtb`, `cma_mb`, `hdmi_mode`, `xorg_driver`), `[wifi]`, `[memory]`, `[performance]` e `[audio]`.
2. **Nunca remova** pinos em `[[protected_gpios]]` (SDMMC, eMMC, UART, IR receiver, Wi-Fi reset, regulators USB/HDMI, amp audio).

## Passo 3 — Developer Mode & Mapeamento Dinâmico IR (Kodi + Web Hub `/dev`)
1. Ative o Developer Mode intra-box pela CLI, pelo Kodi (`Modo Desenvolvedor e Hardware`) ou via Web Hub (`http://<BOX_IP>:8080/dev`):
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev status --host <BOX_IP>
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev enable --host <BOX_IP> --kodi-osd
   ```
2. Dentro do Kodi (**Controle Remoto (Mapeamento)** no Quick Menu ou menu Contas) ou em `/dev`:
   - Selecione a função semântica desejada e pressione **1 botão** no controle remoto.
   - O `ir-mouse-daemon` usa `/dev/lirc0` (`LIRC_MODE_SCANCODE`), bloqueia teclas protegidas de navegação (`UP/DOWN/LEFT/RIGHT/ENTER/OK/BACK/BACKSPACE/ESC`), impõe atribuição determinística **1-para-1** e recarrega `/etc/linuxbox/ir-overrides.json` sem reiniciar.
3. Exporte os overrides aprendidos na Box direto para `remotes/<remote-id>.toml` (ou capture via CLI com `ir capture`):
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml dev export-remote --host <BOX_IP> --remote-id <remote-id> --out remotes/<remote-id>.toml
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --duration 30 --remote-id <remote-id> --out remotes/<remote-id>.toml
   ```
4. Referencie `remote = "<remote-id>"` e `keymap = "<remote-id>.toml"` em `boards/<board-id>.toml`, depois teste:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir map --remote <remote-id>
   ```

## Passo 4 — Mapear LEDs & Validar SSOT
1. Calibre LEDs seguindo `rk322x-led-optical-calibration` (`leds inspect` -> `leds electrical-probe` -> `leds calibrate --camera`).
2. Valide todos os esquemas SSOT antes de gerar imagem ou OTA:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.example.toml validate
   cargo test -p linuxbox-schema
   ```
