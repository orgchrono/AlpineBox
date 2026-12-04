---
name: linuxbox-ssot-deploy
description: >-
  Standard workflow for editing LinuxBox SSOT definitions (boards, editions, remotes, profiles,
  sources, catalog/defaults.toml, i18n/*.toml), regenerating all 8 JSON Schemas, running the full
  offline verification suite, building the native daemon, deploying transactional OTA updates, and
  keeping Git clean. Use whenever modifying SSOT TOMLs, linuxbox-i18n, linuxbox-schema,
  linuxbox-cli, linuxbox-daemon, or assets.
---

# SSOT -> Offline Verification -> OTA Deploy

## Step 1 - Edit SSOT and regenerate schemas
1. Edit `boards/`, `editions/`, `remotes/`, `profiles/`, `catalog/defaults.toml`, `i18n/`, `sources.toml`, or the crates/assets.
2. If any serialized struct, `catalog/defaults.toml`, or `i18n/*.toml` changed, re-export all 8 schemas:
   ```sh
   cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out schemas
   git diff --exit-code schemas/
   ```
3. Keep pure LF (`\n`) line endings and English text in every changed file.

## Step 2 - Mandatory offline gates
On Windows `pwsh` keep `%USERPROFILE%\.cargo\bin` in `PATH`, set `PYTHONDONTWRITEBYTECODE=1`, and clear `LINUXBOX_ASKPASS_*` / `BTV_ASKPASS_*`. The same commands work in `bash`.
```sh
cargo run -p linuxbox-cli -- --lang en-US --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang pt-BR --config linuxbox.example.toml validate
cargo run -p linuxbox-cli -- --lang es-ES --config linuxbox.example.toml validate
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p linuxbox-cli -- --config linuxbox.example.toml build-daemon --arch armv7
python -B -m unittest discover -s tests/python -v
bash -n builder/build-image.sh builder/check-image.sh assets/init.d/*
```
On Windows use Git Bash (`C:\Program Files\Git\bin\bash.exe`) for `bash -n`, never `C:\Windows\System32\bash.exe`. Do not deploy with clippy warnings, schema drift, or partial failures.

## Step 3 - Deploy OTA and verify live (`<BOX_IP>`)
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml deploy --host <BOX_IP> --skip-packages --suite linuxtv
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite system   --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite services --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml test --suite leds     --host <BOX_IP>
cargo run -p linuxbox-cli -- --config linuxbox.toml ir test --host <BOX_IP>
```
The pipeline cross-builds `linuxbox-daemon` for `board.arch` and stages it (set `LINUXBOX_SKIP_DAEMON_BUILD=1` to skip). The apply script unlinks the running binary before copying (prevents `ETXTBSY`).

Pass criteria:
- Verify gate: all checks PASS (`session_mode_linuxtv`, `cma_reserved`, `gpu_hw_gbm`, `kodi_jsonrpc_alive`, `widevine_cdm_valid`, `streaming_addons_ready`, `remote_keymap_and_ir`, `ir_actions_loaded`, `extlinux_boot_menu`).
- `ir_daemon_running` and `led_daemon_running` report `engine=rust`.
- `ir test` shows `daemon=true`, `actions=true`, and `linuxtv`/`pcbox` keys `> 0`.
- Deploy never deletes Disney+, Netflix, or YouTube tokens.

## Step 4 - Git hygiene
Remove `__pycache__/`, `.pyc`, temporary captures in `.linuxbox/`; confirm `CRLF == 0` and a clean `git status -s`; commit descriptively and compare `git rev-parse HEAD` with `origin/main` after pushing.
