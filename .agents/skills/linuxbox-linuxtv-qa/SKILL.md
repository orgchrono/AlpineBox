---
name: linuxbox-linuxtv-qa
description: >-
  Runs end-to-end QA against a live LinuxBox device: verifies LinuxTV Kodi GBM,
  Mali-400 GPU, CMA 128M, Widevine L3, 48 kHz OBS ALSA audio, dual-mode IR actions,
  and captures live screenshots (`linuxbox screen`) for visual verification.
---

# QA Automatizado & Visual LinuxTV / OBS (LinuxBox)

Use esta skill após deploy OTA ou alterações em Kodi, skin, IR, áudio, EDID ou VPU.

## Passo 1 — Suíte End-to-End LinuxTV & IR
Limpe variáveis `*_ASKPASS_*` antes no PowerShell e execute:
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite linuxtv --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml dev status --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml board match --host <BOX_IP>
```
Confirme `PASS` para:
- `session_mode_linuxtv` (`kodi-gbm` ativo, sem `Xorg` rodando por baixo)
- `cma_reserved` (`cma=128M` / `>= 131072 kB`)
- `gpu_mali400_gbm` (`GL_RENDERER = Mali400`, zero fallback por software)
- `kodi_jsonrpc_alive` (`127.0.0.1:8085` respondendo `pong`)
- `widevine_cdm_valid` + `streaming_addons_ready`
- `ir_actions_loaded` (`/etc/linuxbox/ir-actions.json` com ações `linuxtv` e `pcbox`), `/dev/lirc0` aberto em `ir-mouse-daemon`, guarda `10-linuxbox-power.conf` ativo + `extlinux_boot_menu` (`DEFAULT LinuxTV_Kodi`, `LABEL PCBox_Desktop`), e Web Hub `/dev` / `/api/dev` / `/api/dev/logs` HTTP `200`.

## Passo 2 — Captura Visual de Tela (`linuxbox screen`)
Capture a tela diretamente da Box ou via OBS Studio WebSocket/HTTP snapshot e inspecione a imagem gerada:
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml screen --mode kodi --host <BOX_IP> --out .linuxbox/qa-kodi.png
# Modos disponíveis: auto | kodi | drm | x11 | obs (--obs-url http://127.0.0.1:4455/snapshot.png)
```
Confira visualmente se `skin.linuxbox` exibe o idioma configurado, cards sem recorte no Wall `500`, acesso **PCBox** visível na barra/menu de energia e ausência de diálogos de erro (`key.requirement` ou aviso HDMI). Exclua PNGs temporários após inspeção.

## Passo 3 — Invariantes de Áudio OBS (48 kHz), EDID & Sessões
- Em placas antigas como **Blackmagic `BMD HDMI`** (`pclk <= 75000 kHz`), `linuxtv-init` deve selecionar `720p60` automaticamente; em TVs (`pclk > 75000 kHz`), `1080p60`.
- Áudio HDMI ALSA fixo em `48000 Hz`, `channels=1` (2.0), `config=1` (Fixed), `passthrough=false`, `streamsilence=1`, com `pulseaudio` encerrado.
- Verifique ausência de processos bloat (`modemmanager`, `gpsd`, `geoclue`, `upowerd`, `colord`, `cupsd`, `haveged`) e integridade dos tokens Disney+ (`script.module.slyguy/settings.db`), Netflix (`nf_*.sqlite3`) e YouTube (`access_manager.json`).
