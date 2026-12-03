---
name: linuxbox-board-bringup
description: >-
  Guides bringing up a new TV Box or SBC in LinuxBox SSOT: non-destructive SSH
  hardware probing (`linuxbox board probe`), safe GPIO pruning, optical LED
  calibration, NEC IR remote scancode capture (`linuxbox ir capture`), and SSOT
  validation before adding `boards/<id>.toml` and `remotes/<id>.toml`.
---

# Bring-Up de Nova Placa & Controle IR (LinuxBox)

Use esta skill ao portar uma nova TV Box ARM/RK322x para o ecossistema LinuxBox com **zero hardcode**.

## Passo 1 — Coletar Hardware Scaffold Seguro via SSH
Com a Box ligada na rede (Armbian/Linux ou base inicial):
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml board list
cargo run -p linuxbox-cli -- --config linuxbox.toml board probe --host <BOX_IP> --out boards/<board-id>.toml
```
O `board probe` lê `/proc/device-tree/{model,compatible}`, RAM real, blocos `/sys/block`, placas ALSA (`aplay -l`), interfaces de rede/BT, dispositivos `/dev/input/event*` e `led-ctl --inspect-json` (populando `[[protected_gpios]]` automaticamente).

## Passo 2 — Ajustar `boards/<board-id>.toml`
1. Revise `id`, `name`, `soc`, `ram_mb`, `dtb_hints`, `[storage]` (LBA bootloader vs SD/eMMC), `[boot]` (`dtb`, `fallback_dtb`, `cma_mb = 128`, `hdmi_mode`), `[wifi]`, `[memory]` (`default_zram_mb = 384`, `zram_algo = "lz4"`), `[performance]` e `[audio]`.
2. **Nunca remova** pinos em `[[protected_gpios]]` (SDMMC, eMMC, UART2, IR receiver, Wi-Fi reset, regulators USB/HDMI, amp audio).

## Passo 3 — Capturar Controle Remoto IR (`linuxbox ir capture`)
1. Capture os scancodes pressionando cada tecla apontando para a Box:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.toml ir capture --host <BOX_IP> --duration 30 --remote-id <remote-id> --out remotes/<remote-id>.toml
   ```
2. Complete os mapeamentos semânticos `[actions.linuxtv]` e `[actions.pcbox]` (use [`remotes/btv-e9-nec.toml`](../../../remotes/btv-e9-nec.toml) como referência: `BTN_MOUSE`, `KEY_TV`, `KEY_VIDEO`, `KEY_HOME`, `KEY_CONFIG`, `KEY_MENU`, `KEY_POWER`).
3. Referencie `remote = "<remote-id>"` e `keymap = "<remote-id>.toml"` em `boards/<board-id>.toml`, depois teste:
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
