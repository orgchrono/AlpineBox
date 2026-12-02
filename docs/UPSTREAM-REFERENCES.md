# AlpineBox — Matriz de Referências Upstream & Guia de Reprodutibilidade para Fork

Este documento centraliza todas as referências externas utilizadas pelo **AlpineBox** (antigo protótipo *BTV E9 Nura Fusion*), organizadas como **Single Source of Truth (SSOT)** em [`sources.toml`](../sources.toml) e propagadas para o dispositivo via `/etc/btv/sources.json`.

Quem fizer **fork** deste repositório não precisa caçar URLs espalhadas em scripts legados nem montar ambientes secretos manualmente: basta consultar [`sources.toml`](../sources.toml) e usar os comandos `btv sources list`, `btv sources check` e `btv sources fetch`.

---

## Visão Geral dos 3 Pilares (Arquitetura de Fusão)

O AlpineBox combina três projetos upstream sobre o SoC **Rockchip RK3229 / RK322x (ARMv7 Cortex-A7 + Mali-400 MP2)**:

| Pilar / Upstream | O que fornece ao AlpineBox | Onde é usado no repo / imagem | URL Canônica | Verificação SHA-256 |
| :--- | :--- | :--- | :--- | :--- |
| **1. Armbian (`rk322x-box`)** | Bootloader (`idbloader`/`u-boot`/`trust`), kernel `current-rockchip` (`6.18.x`), `/lib/modules`, `/lib/firmware`, `rk322x-box.dtb` (`45668 B`) e overlays `.dtbo` | [`builder/build-image.sh`](../builder/build-image.sh) (`fusion` e `armbian`) + [`builder/patch-dtb.py`](../builder/patch-dtb.py) | <https://armbian.com/boards/rk322x-box> / <https://github.com/armbian/community/releases> | Pinado em `[images.armbian]` + fallback automático via GitHub Releases API (`digest` SHA-256) |
| **2. Nura (ex-postmarketOS) + Alpine Linux (`armv7`)** | Origem histórica do rootfs `rockchip-rk322x` (`ID=nura`, `ID_LIKE=alpine`), OpenRC, `pmbootstrap`/`pmaports` e `alpine-minirootfs` `edge` (`main`, `community`, `testing`) | [`builder/build-image.sh`](../builder/build-image.sh) + [`profiles/`](../profiles/) + temas `Nura-*` autocontidos em [`assets/desktop/`](../assets/desktop/) | <https://nura.eco/> / <https://wiki.nura.eco/wiki/Generic_RK322X_(rockchip-rk322x)> / <https://dl-cdn.alpinelinux.org/alpine> | `[alpine].minirootfs_sha256` pinado em [`sources.toml`](../sources.toml) |
| **3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)** | Target opcional puro `libreelec`, regras de permissão VPU/DRM/RGA/DMA-Heap/CEC e stack **Kodi 21 Omega (GBM)** + add-ons de streaming + Widevine CDM em runtime | [`profiles/linuxtv.toml`](../profiles/linuxtv.toml), [`btv-linuxtv-setup`](../assets/usr-local-bin/btv-linuxtv-setup), [`btv-linuxtv-init`](../assets/usr-local-bin/btv-linuxtv-init), [`99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) | <https://ilmich.libreelec.tv/> / <https://mirrors.kodi.tv/addons/omega/addons.xml.gz> / <https://slyguy.uk/> | `[images.libreelec].sha256` pinado em [`sources.toml`](../sources.toml); Widevine validado por MD5 no manifesto + `dlopen` |
| **Rockchip (`rkbin` / `rkdeveloptool`)** | Miniloader USB Maskrom (`rk322x_miniloader_at_v2.56.bin`, VID `2207` / PID `320b`) e ferramenta de gravação eMMC | `btv flash` ([`builder_cmd.rs`](../crates/btv-cli/src/builder_cmd.rs)) | <https://github.com/rockchip-linux/rkbin> / <https://github.com/rockchip-linux/rkdeveloptool> | `[rkbin].loader_sha256` pinado em [`sources.toml`](../sources.toml) |

---

## 1. Armbian (`rk322x-box` / CSC `jock` / Paolo Sabatino)

- **Papel no build (`--target fusion` e `--target armbian`):**
  - No target `fusion`, o [`builder/build-image.sh`](../builder/build-image.sh) descompacta a imagem base Armbian, preserva `/boot`, `/lib/modules`, `/lib/firmware`, o bootloader RK322x gravado nos setores iniciais e extrai `rk322x-box.dtb` + `.dtbo`.
  - Em seguida aplica `rk322x-emmc.dtbo` + `rk322x-led-conf*.dtbo` (se presentes) e executa [`builder/patch-dtb.py`](../builder/patch-dtb.py), habilitando GPU Mali-400, HDMI, IR e MMC e silenciando LEDs no boot (`default-state = "off"`).
  - O kernel de produção observado na BTV E9 usa a linha `current-rockchip` (`6.18.x`).
- **Política rolling de tags `trunk.*` e resolução automática:**
  - O repositório [`armbian/community`](https://github.com/armbian/community/releases) remove tags `trunk.*` antigas periodicamente (por exemplo, `26.11.0-trunk.83` já retorna `404`), e algumas tags mais novas (como `26.11.0-trunk.147`) são publicadas sem builds `rk322x`.
  - A versão ativa atualmente pinada em [`sources.toml`](../sources.toml) é **`Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz`**.
  - Se a URL pinada retornar erro (ex.: 404 após rotação de releases), `resolve_image_source()` em [`builder_cmd.rs`](../crates/btv-cli/src/builder_cmd.rs) e `btv sources check` consultam automaticamente `releases_api_url` (`https://api.github.com/repos/armbian/community/releases?per_page=10`), varrem os releases até achar o primeiro asset que casa com `asset_contains` (`["Rk322x-box", "trixie_current", "_minimal.img.xz"]`) e validam o download contra o campo `digest` (`sha256:...`) retornado pela própria API do GitHub.
- **Código-fonte & Utilitário SD (Multitool):**
  - Scripts/patches Armbian RK322x: <https://github.com/paolosabatino/armbian-build>.
  - **Multitool (`images.multitool`)**: utilitário SD opcional criado pelo mantenedor `jock` para backup da NAND/eMMC original Android e flash inicial via cartão SD. Como `users.armbian.com` apresenta mismatch de certificado TLS em clientes estritos, `sources.toml` aponta `[images.multitool].page_url` para o tópico oficial de suporte no fórum Armbian: <https://forum.armbian.com/topic/12656-csc-armbian-for-rk322x-tv-boxes/>.

---

## 2. Nura (ex-postmarketOS `rockchip-rk322x`) & Alpine Linux

- **Contexto do rebrand (`postmarketOS` → `Nura`):**
  - O projeto anteriormente conhecido como *postmarketOS* passou a adotar o nome **Nura** (<https://nura.eco/>). Na Box em operação, `/etc/os-release` identifica `ID="nura"`, `ID_LIKE="alpine"` e `HOME_URL="https://nura.eco/"`.
  - Os antigos endereços `gitlab.postmarketos.org/postmarketOS/{pmbootstrap,pmaports}` e `mirror.postmarketos.org` redirecionam atualmente para `gitlab.nura.eco/nura/{pmbootstrap,pmaports}` e `mirror.nura.eco/postmarketos/main`.
  - Página de hardware wiki canônica: <https://wiki.nura.eco/wiki/Generic_RK322X_(rockchip-rk322x)>.
- **Dois caminhos suportados pelo `builder/build-image.sh` (target `fusion`):**
  1. **Caminho A — Bootstrap autônomo (padrão para forks / CI):** quando não há chroot local do `pmbootstrap`, o script baixa `alpine-minirootfs-3.24.4-armv7.tar.gz` direto do espelho oficial Alpine (<https://dl-cdn.alpinelinux.org/alpine>), valida o SHA-256 configurado em `[alpine].minirootfs_sha256`, habilita os repositórios `edge/{main,community,testing}` e instala todos os pacotes SSOT em chroot via `qemu-arm-static` + `apk`.
  2. **Caminho B — Chroot / imagem `pmbootstrap` local (opcional avançado):** caso existam `~/pmb_work/chroot_rootfs_rockchip-rk322x` ou `~/pmb_export/rockchip-rk322x.img` montados localmente para o target `rockchip-rk322x`, o builder aproveita essa árvore antes de recorrer ao `minirootfs`.
- **Branding `Nura-*` no Desktop E16:**
  - Os ícones SVG (`assets/desktop/icons/nura_*.svg`), atalhos `.desktop` (`assets/desktop/desktop-entries/`), esquema de perfil Firefox (`nura.default`) e variações de tema (`Nura-CyberDark`, `Nura-Nordic-Blue`, `Nura-MacOS-Glass` em `btv-theme-switcher`) são **100% autocontidos** neste repositório, sem dependência de pacotes externos para renderização visual.

---

## 3. Kodi (LinuxTV) & LibreELEC RK322x (`ilmich`)

- **Target `libreelec` & Referência de Hardware VPU/DRM:**
  - Builds LibreELEC para RK322x mantidos por `ilmich`:
    - Índice principal: <https://ilmich.libreelec.tv/>
    - Série ativa configurada (`libreelec-12`, Kodi 21 Omega): `LibreELEC-RK322X.arm-12.2-nightly-20260311-1b9970a-rk322x.img.gz` (SHA-256 `6d0a24f734387f409cfc0c5df44193f2af791a8bf740d4f978bd6e29602f2d29`).
    - Referência legada (`libreelec-11`, citada originalmente em `legacy/btv.sh`): `LibreELEC-RK322X.arm-11.0-nightly-20240218-d7324fb-rk322x.img.gz` (SHA-256 `f8c383c16bb5a28ca634b1b106c0e23fb18d94f1509f1bbc088c14d34f6ade87`).
    - Código-fonte LibreELEC RK322x: <https://github.com/ilmich/LibreELEC.tv>.
  - As permissões diretas de aceleração de vídeo/hardware VPU (`rkvdec`/`hantro`/`mpp_service`), RGA (`rga`), DRM GBM, `dma_heap` e `cec` em [`assets/etc/udev/99-rk322x-vpu.rules`](../assets/etc/udev/99-rk322x-vpu.rules) e [`assets/desktop/mpv.conf`](../assets/desktop/mpv.conf) derivam diretamente desse paradigma no RK3229.
- **Modo LinuxTV (Kodi GBM sobre Alpine/Nura + Hardware VPU `v4l2-request`):**
  - Pacotes (`kodi-gbm`, `mesa-gbm`, `kodi-inputstream-*`, `libcec`, dependências Python): declarados em [`profiles/linuxtv.toml`](../profiles/linuxtv.toml).
  - Inicialização & compatibilidade musl/glibc/VPU: [`btv-start-linuxtv`](../assets/usr-local-bin/btv-start-linuxtv) limpa `DISPLAY`/`LIBGL_ALWAYS_SOFTWARE`/`KODI_HOME`, carrega `cpufreq-dt` (`1,2 GHz` `ondemand`) e ajusta a Mali-400 GPU (`500 MHz` `performance`), isola `LD_PRELOAD=/usr/local/lib/libbtv-wvcompat.so` (shim C `fcntl64`) e `LD_LIBRARY_PATH=/usr/local/lib/btv-ffmpeg-v4l2request` (FFmpeg `6.0.1` recompilado com os patches `v4l2-request` e `v4l2-drmprime` do LibreELEC-12.2 para `rkvdec`/`hantro_vpu` + VOP `Direct to Plane`), executa `btv-linuxtv-init` e restaura o ambiente limpo ao voltar para o Desktop E16.
  - **Build reproduzível da VPU (`build-ffmpeg-v4l2request.sh`)**: [`builder/build-ffmpeg-v4l2request.sh`](../builder/build-ffmpeg-v4l2request.sh) baixa `ffmpeg-6.0.1.tar.xz` (SHA-256 `9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623`) e os 3 patches pinados de `LibreELEC/LibreELEC.tv` (`libreelec-12.2`: `ffmpeg-001-libreelec.patch`, `ffmpeg-001-v4l2-request.patch`, `ffmpeg-001-v4l2-drmprime.patch`), valida todos os símbolos ABI contra `/usr/bin/kodi-gbm` e instala as bibliotecas isoladas em `/usr/local/lib/btv-ffmpeg-v4l2request`.
  - **Separação de targets em [`builder/build-image.sh`](../builder/build-image.sh)**:
    - `--target desktop`: AlpineBox Desktop puro (E16 + Firefox + Web Hub), filtrando pacotes Kodi/LinuxTV e sem entrada `LinuxTV_Kodi` no `extlinux.conf`.
    - `--target libreelec`: LibreELEC RK322x dedicado (`[images.libreelec]`) com DTB BTV, keymap IR `btv_e9.toml` e controlador de LEDs.
    - `--target fusion`: imagem unificada Dual-Mode (Desktop E16 + LinuxTV Kodi GBM alternáveis em ~3s sem reboot ou via menu `extlinux`).
  - **Provisão de Widevine ARMv7 e Add-ons via SSOT**: todas as URLs de Widevine (`widevine_modules_url`, `widevine_base_url`) e os 4 repositórios (`kodi_omega`, `slyguy`, `castagnait`, `sandmann79`) ficam declarados em `[kodi]` dentro de [`sources.toml`](../sources.toml), são renderizados em `/etc/btv/sources.json` pelo `btv render` / `btv deploy` / `btv build` e consumidos dinamicamente em runtime por `load_kodi_sources()` dentro de [`btv-linuxtv-setup`](../assets/usr-local-bin/btv-linuxtv-setup).

---

## 4. Guia Rápido para Quem Faz Fork (`Fork Checklist`)

1. **Validar SSOT e conferir o catálogo completo de fontes:**
   ```sh
   cargo run --release -p btv-cli -- --config btv.example.toml validate
   cargo run --release -p btv-cli -- --config btv.example.toml sources list
   cargo run --release -p btv-cli -- --config btv.example.toml sources check
   ```
2. **Gerar sua configuração local (`btv.toml`, ignorada no Git):**
   ```sh
   cargo run --release -p btv-cli -- init
   ```
3. **Pré-baixar artefatos com validação SHA-256 para `.btv/cache/` (opcional antes do build/flash):**
   ```sh
   cargo run --release -p btv-cli -- sources fetch --target rkbin
   cargo run --release -p btv-cli -- sources fetch --target all
   ```
4. **Montar imagem completa do zero (`fusion` ou `libreelec`) e gravar via Maskrom:**
   ```sh
   cargo run --release -p btv-cli -- build --target fusion --compress
   cargo run --release -p btv-cli -- flash
   ```
   *(Para builds totalmente offline ou kernels/imagens customizadas, informe `--base-image <caminho/para/imagem.img.xz>`.)*
5. **Atualizar uma Box já em rede via OTA determinístico:**
   ```sh
   cargo run --release -p btv-cli -- discover
   cargo run --release -p btv-cli -- deploy --host <IP_DA_BOX>
   ```

**O que vai no Git vs. o que fica fora (baixado/gerado):**
- **Versionado no Git**: código Rust (`crates/`), manifesto SSOT (`boards/`, `profiles/`, `btv.example.toml`, `sources.toml`), schemas JSON (`schemas/`), assets reais (`assets/`), scripts/patchers de imagem (`builder/`), testes (`tests/`) e docs (`docs/`).
- **Não versionado (`.gitignore`: `.btv/`, `target/`, `btv.toml`)**: imagens baixadas e validadas em `.btv/cache/`, imagens geradas em `.btv/out/`, arquivos temporários em `.btv/stage/` e binários runtime baixados na Box (como `libwidevinecdm.so` e add-ons em `/home/<user>/.kodi/`).

---

## 5. Créditos, Atribuições & Licenças Upstream

| Componente / Projeto | Contribuição / Escopo | Licença Upstream (referência) | Link Oficial |
| :--- | :--- | :--- | :--- |
| **AlpineBox (este repo)** | Orquestrador SSOT Rust, CLI, Web Hub, IR/LED daemons, patches DTB/LinuxTV | MIT ([`LICENSE`](../LICENSE)) | <https://github.com/orgchrono/AlpineBox> |
| **Armbian & `rk322x-box` (`jock`, `paolosabatino`)** | Suporte U-Boot/kernel/overlays para placas Rockchip RK322x e imagens base `trixie_current` | GPLv2 (scripts/kernel) | <https://armbian.com/boards/rk322x-box> · <https://github.com/paolosabatino/armbian-build> |
| **Nura (ex-postmarketOS)** | Base histórica do port `rockchip-rk322x`, ferramentas `pmbootstrap`/`pmaports` | GPLv3 | <https://nura.eco/> · <https://gitlab.nura.eco/nura/pmaports> |
| **Alpine Linux** | Distribuição leve `armv7` + gerenciador `apk` usados no rootfs de runtime | MIT / GPL (por pacote) | <https://alpinelinux.org/> |
| **LibreELEC RK322x (`ilmich`)** | Builds LibreELEC para RK322x e referência de permissões VPU/RGA/DRM/DMA-Heap | GPLv2 | <https://ilmich.libreelec.tv/> · <https://github.com/ilmich/LibreELEC.tv> |
| **Kodi (`xbmc`)** | Media center Open Source usado na sessão LinuxTV (`kodi-gbm`) | GPLv2+ | <https://kodi.tv/> |
| **SlyGuy / CastagnaIT / Sandmann79** | Add-ons e repositórios Kodi de terceiros para streaming (instalados em runtime pelo usuário) | Variadas (repositórios públicos Kodi) | <https://slyguy.uk/> · <https://github.com/CastagnaIT/plugin.video.netflix> · <https://github.com/Sandmann79/xbmc> |
| **Rockchip (`rkbin` / `rkdeveloptool`)** | Miniloader DDR/Trust/USB Maskrom e utilitário de flash USB | Rockchip proprietary blobs (`rkbin`) / GPLv2 (`rkdeveloptool`) | <https://github.com/rockchip-linux/rkbin> · <https://github.com/rockchip-linux/rkdeveloptool> |

> [!IMPORTANT]
> **`libwidevinecdm.so` (Google Widevine CDM):** arquivo binário proprietário de terceiros. Este repositório **nunca** inclui nem redistribui `libwidevinecdm.so`; quando habilitado pelo usuário na Box (`btv-linuxtv-setup`), ele é baixado em tempo de execução diretamente do manifesto upstream na própria máquina do usuário.
