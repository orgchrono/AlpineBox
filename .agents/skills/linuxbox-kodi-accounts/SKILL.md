---
name: linuxbox-kodi-accounts
description: >-
  Manages the 3-track LinuxBox Kodi Account Router (`service.linuxbox.accounts`, `account-hub`, Web
  Hub `/accounts`), offline QR activation overlays, YouTube Data API v3 `client_secret` setup,
  YouTube Livre (`plugin.video.linuxbox.ytfree`), and safe token preservation across streaming
  add-ons.
---

# Kodi Accounts, Offline QR and Streaming Services

## Three-track architecture
1. **Track 1 - Google / YouTube (`#google`)**
   - [`account-hub`](../../../assets/usr-local-bin/account-hub) diagnoses four states (`api_missing`, `partial`, `ready_for_oauth`, `connected`) by inspecting `settings.xml`, `api_keys.json`, and `access_manager.json`.
   - `service.linuxbox.accounts` intercepts `key.requirement` / `ytaddon.page.link/keys` error screens and redirects to `http://<BOX_IP>:8080/accounts#google`, where users import `client_secret_*.json`, validate the Data API v3 key, and follow labeled OAuth steps (`Step 1/N`).
   - Zero-API alternative: **YouTube Livre** (`plugin.video.linuxbox.ytfree`) for search and feeds without Google Cloud keys.
2. **Track 2 - Streaming subscriptions (Disney+, Netflix, Max, Prime, Paramount+)**
   - Offline ISO/IEC 18004 QR codes shown next to Kodi activation dialogs (`DialogConfirm.xml` with `LinuxBoxQR.Hint`).
   - Local vault `~/.config/linuxbox/accounts.json` (`0600`), non-destructive email discovery, `NFAuthenticationKey.key` upload for Netflix, remote typing via Kodi JSON-RPC.
3. **Track 3 - Free live TV**: Pluto TV, Samsung TV Plus, and Plex Live alongside YouTube Livre.

## Critical safety and persistence rules
Never delete or overwrite:
- `userdata_*` in `script.module.slyguy/settings.db` (Disney+ / Paramount+)
- `/home/<user>/.kodi/userdata/addon_data/plugin.video.netflix/database/nf_*.sqlite3` and `NFAuthenticationKey.key`
- `/home/<user>/.kodi/userdata/addon_data/plugin.video.youtube/{access_manager.json,api_keys.json}`

## Verification
- Offline tests: `python -B -m unittest tests.python.test_accounts -v` (while `account-hub` is still Python; move to Rust tests after migration).
- Live: open the manager with the IR button mapped to `kodi:accounts` or via Web Hub `/accounts`, then run `linuxbox test --suite linuxtv --host <BOX_IP>` and confirm `streaming_addons_ready` PASS.
