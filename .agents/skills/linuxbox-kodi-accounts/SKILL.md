---
name: linuxbox-kodi-accounts
description: >-
  Manages the 3-track LinuxBox Kodi Account Router (`service.linuxbox.accounts`,
  `account-hub`, Web Hub `/accounts`), offline QR activation overlays, YouTube Data
  API v3 `client_secret` setup, YouTube Livre (`plugin.video.linuxbox.ytfree`), and
  safe token preservation across streaming add-ons.
---

# Pipeline de Contas Kodi, QR Offline & Streamings (LinuxBox)

## Arquitetura em 3 Trilhas
1. **Trilha 1 — Google / YouTube (`#google`)**:
   - [`account-hub`](../../../assets/usr-local-bin/account-hub) diagnostica 4 estados (`api_missing`, `partial`, `ready_for_oauth`, `connected`) inspecionando `settings.xml`, `api_keys.json` e `access_manager.json`.
   - `service.linuxbox.accounts` intercepta telas de erro `key.requirement` / `ytaddon.page.link/keys` e direciona para o fluxo guiado em `http://<BOX_IP>:8080/accounts#google`, permitindo importar `client_secret_*.json`, validar chave Data API v3 e rotular passos OAuth (`Passo 1/N`).
   - Alternativa zero-API: **YouTube Livre (`plugin.video.linuxbox.ytfree`)** para busca e feeds sem chaves Google Cloud.
2. **Trilha 2 — Assinaturas Streaming (Disney+, Netflix, Max, Prime, Paramount+)**:
   - QR Codes offline ISO/IEC 18004 exibidos lado a lado nos diálogos de ativação do Kodi (`DialogConfirm.xml` com `LinuxBoxQR.Hint`).
   - Cofre local em `~/.config/linuxbox/accounts.json` (`0600`) + leitura não-destrutiva de e-mails conectados + upload de `NFAuthenticationKey.key` para Netflix + digitação remota via Kodi JSON-RPC `:8085`.
3. **Trilha 3 — TV Ao Vivo Gratuita**: Pluto TV, Samsung TV Plus e Plex Live integrados separadamente junto ao YouTube Livre.

## Regras Críticas de Segurança & Persistência
- **Nunca** apagar ou sobrescrever:
  - `userdata_*` em `script.module.slyguy/settings.db` (Disney+ / Paramount+)
  - `/home/<user>/.kodi/userdata/addon_data/plugin.video.netflix/database/nf_*.sqlite3` e `NFAuthenticationKey.key`
  - `/home/<user>/.kodi/userdata/addon_data/plugin.video.youtube/{access_manager.json,api_keys.json}`
- Ao validar mudanças no router de contas, confira testes offline em `tests/python/test_account_hub.py` e abra o gerenciador ao vivo pelo botão IR configurado (`kodi:accounts`) ou via Web Hub `/accounts`.
