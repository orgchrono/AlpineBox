---
name: linuxbox-ssot-deploy
description: >-
  Standard workflow for editing LinuxBox SSOT definitions (boards, editions, remotes,
  profiles, sources, catalog/defaults.toml, i18n/*.toml), regenerating all 8 JSON Schemas,
  running the full offline verification suite, deploying transactional OTA updates to the
  RK3229 Box, and keeping Git clean. Use whenever modifying SSOT TOMLs, linuxbox-i18n,
  linuxbox-schema, linuxbox-cli, or assets.
---

# Workflow SSOT -> Verificação Offline -> Deploy OTA (LinuxBox)

## Passo 1 — Editar SSOT & Regenerar Schemas
1. Edite as definições declarativas em `boards/*.toml`, `editions/*.toml`, `remotes/*.toml`, `profiles/*.toml`, `catalog/defaults.toml`, `i18n/*.toml`, `sources.toml`, `crates/linuxbox-i18n/`, `crates/linuxbox-schema/` ou `assets/`.
2. Se qualquer struct serializada em `crates/linuxbox-schema` / `crates/linuxbox-i18n`, `catalog/defaults.toml` ou `i18n/*.toml` mudar, compile e reexporte todos os 8 schemas:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas
   git diff --exit-code schemas/
   ```
3. Garanta finais de linha **LF puro (`\n`)** em todos os arquivos alterados.

## Passo 2 — Bateria Offline Obrigatória
No Windows, mantenha `%USERPROFILE%\.cargo\bin` no `PATH`, use `python -B` (`PYTHONDONTWRITEBYTECODE=1`) e limpe `LINUXBOX_ASKPASS_*` / `BTV_ASKPASS_*` antes de comandos SSH. Execute na ordem:
```sh
cargo run -p linuxbox-cli -- --lang en-US --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang pt-BR --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang es-ES --config linuxbox.example.toml validate
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python -B -m unittest discover -s tests/python -v
bash -n builder/build-image.sh builder/check-image.sh assets/init.d/*
```
Não avance para deploy ou commit com avisos do Clippy, drift de schema ou falhas parciais.

## Passo 3 — Deploy OTA & Verificação ao Vivo na Box (`<BOX_IP>`, ex. `192.168.100.5`)
Com a Box acessível na LAN e `linuxbox.toml` local configurado (`linuxbox init`):
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml deploy --host <BOX_IP> --skip-packages --suite linuxtv
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite linuxtv --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml leds status --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
```
Critérios de aprovação ao vivo:
- `[6/7] Verify Gate` reporta todos os checks **PASS** (`session_mode_linuxtv`, `cma_reserved`, `gpu_mali400_gbm`, `kodi_jsonrpc_alive`, `widevine_cdm_valid`, `streaming_addons_ready`, `remote_keymap_and_ir`, `ir_actions_loaded`, `extlinux_boot_menu`).
- `linuxbox leds status` mostra `led-ctl`, `kernel_gpio_leds=unbound` e **zero `[MISSING]`** em `[semantics]`.
- `linuxbox ir test` confirma `daemon=true`, `init_default=true`, `actions=true` com chaves de `linuxtv` e `pcbox` > 0.
- `linuxbox deploy` **nunca** apaga tokens de Disney+ (`script.module.slyguy/settings.db`), Netflix (`nf_*.sqlite3`) ou YouTube (`access_manager.json` / `api_keys.json`).

## Passo 4 — Higiene Git
1. Remova `__pycache__/`, `.pyc` e capturas temporárias em `.linuxbox/` (mantenha `linuxbox.toml` e `.linuxbox/backups/`, que são git-ignored).
2. Verifique `CRLF_COUNT = 0` e confira `git status -s` sem arquivos temporários ou `target/`.
3. Faça commit descritivo e valide `git rev-parse HEAD` == `origin/main` após `git push origin main`.
