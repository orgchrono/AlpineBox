---
name: alpinebox-ssot-deploy
description: >-
  Standard workflow for editing AlpineBox SSOT files, regenerating JSON Schemas,
  running the full Windows offline verification suite, deploying OTA updates to the
  RK3229 Box, and keeping Git clean. Use whenever modifying boards, profiles, schemas,
  btv-schema, btv-cli, or assets prior to deploy or commit.
---

# Workflow SSOT -> Verificação Offline -> Deploy OTA (AlpineBox)

## Passo 1 — Editar SSOT & Regenerar Schemas
1. Edite as definições declarativas em `boards/*.toml`, `profiles/*.toml`, `crates/btv-schema/` ou `assets/`.
2. Se qualquer struct serializada em `crates/btv-schema` mudar (ex.: `BoardSpec`, `LedPinDrive`, `UserConfig`), compile e reexporte os schemas:
   ```sh
   cargo build --bin btv
   btv schema export --out schemas
   ```
3. Normalize finais de linha **LF (`\n`)** em todos os arquivos alterados de `assets/`, `boards/`, `docs/` e `schemas/`.

## Passo 2 — Bateria Offline Obrigatória
No Windows, mantenha `%USERPROFILE%\.cargo\bin` no `PATH` e `PYTHONDONTWRITEBYTECODE=1`. Execute na ordem:
```sh
cargo build --workspace
btv validate --config btv.example.toml
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python -B -m unittest discover -s tests/python -v
bash -n <scripts POSIX em scripts/ e assets/>
```
Não avance para deploy ou commit com avisos do Clippy ou falhas parciais.

## Passo 3 — Deploy OTA & Verificação na Box (`192.168.100.44`)
Com a Box acessível na LAN (`eth0` conectado):
```sh
btv deploy --config btv.example.toml --host 192.168.100.44 --skip-packages
btv leds status --config btv.example.toml --host 192.168.100.44
```
Critérios de aprovação ao vivo:
- `[6/7] Verify Gate` reporta **25/25 checks PASS** (incluindo `leds::led_daemon_running`, `kernel_working_unbound=True`, `leds::protected_gpios_untouched` e `leds::electrical_readback`).
- `btv leds status` exibe a versão atual de `btv-led-ctl`, `kernel_gpio_leds=unbound`, estado real da interface ativa (`wired:ok` / `wifi:ok` / `degraded` / `down`) e **zero `[MISSING]`** em `[semantics]`.

## Passo 4 — Higiene Git
1. Remova eventuais `__pycache__/` e artefatos temporários como `.btv/net-vision-calib.json`.
2. Confirme via `git status -s` que nenhum arquivo de `scratch/`, `.btv/`, `.pyc` ou `target/` está incluído.
3. Faça commit descritivo e confira `git rev-parse HEAD` == `origin/main` após `git push`.
