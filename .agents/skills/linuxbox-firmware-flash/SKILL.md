---
name: linuxbox-firmware-flash
description: >-
  Builds reproducible LinuxBox OS images across editions (`fusion`, `tv`, `pcbox`,
  `core`, `libreelec`, `armbian`) with 3-layer rootfs caching and flashes straight to
  internal eMMC via Rockchip USB Maskrom (`rkdeveloptool`) on Linux or Windows WSL2.
---

# Build de Firmware & Flash Direto na eMMC (LinuxBox)

## Passo 1 — Conferir Fontes & Editar/Selecionar Edição
Inspecione [`sources.toml`](../../../sources.toml) e as edições em `editions/*.toml`:
```sh
cargo run -p linuxbox-cli -- --config linuxbox.toml sources check
```
Edições disponíveis no `--target` de `linuxbox build`:
- `fusion` *(padrão)*: Dual-Mode (`minirootfs` -> `core-rootfs` -> `tv-rootfs` + `pc-rootfs`), abre direto em **LinuxTV** com troca para **PCBox**.
- `tv`: appliance enxuto dedicado ao **LinuxTV** (Kodi 21 GBM + VPU + Accounts + Web Hub), sem X11/E16.
- `pcbox` *(alias `desktop`)*: estação leve **PCBox** (E16 + Tint2 + navegador + Web Hub), sem Kodi.
- `core`: base headless ultraleve (`<80 MiB` RAM) OpenRC + SSH + rede + LEDs.
- `libreelec` / `armbian`: imagens upstream adaptadas com DTB, IR e controlador de LEDs da placa.

## Passo 2 — Gerar Imagem (`linuxbox build`)
Compile nativamente no Linux, WSL2 ou Docker (`--rootfs-cache` acelera builds repetidos reutilizando a camada `core-rootfs`):
```sh
cargo run --release -p linuxbox-cli -- --config linuxbox.toml build --target fusion --compress --uboot-fdt
```
A imagem e o arquivo `.sha256` saem em `.linuxbox/out/` após validação automática por [`builder/check-image.sh`](../../../builder/check-image.sh).

## Passo 3 — Backup Obrigatório de 4 MiB antes de U-Boot FIT / Flash
Antes de aplicar `--uboot-fdt` em uma eMMC já funcional via SSH:
```sh
sudo mkdir -p /var/backups/linuxbox
sudo dd if=/dev/mmcblk2 of=/var/backups/linuxbox/emmc_bootloader_4mb_orig.img bs=1M count=4 status=none
sha256sum /var/backups/linuxbox/emmc_bootloader_4mb_orig.img
```
Confira que o cabeçalho FIT alterado tem `== 1536` bytes e `fdt-1` compilado com `dtc` tem `<= 65536` bytes antes de escrever setores `0x40000` / `0x184200`.

## Passo 4 — Flash USB Maskrom na eMMC (`linuxbox flash`)
Sem precisar de cartão SD após gravado:
1. Conecte cabo USB-A Macho-Macho na porta OTG segurando o botão Reset/Maskrom (`gpiochip3:25`).
2. No Windows, anexe o dispositivo Rockchip (`2207:320b`) ao WSL2 (PowerShell Admin):
   ```powershell
   usbipd list
   usbipd bind --busid <BUSID>
   usbipd attach --wsl --busid <BUSID>
   ```
3. Execute o flash LBA `0x0`:
   ```sh
   cargo run --release -p linuxbox-cli -- --config linuxbox.toml flash
   ```
   Sequência executada internamente: `rkdeveloptool db <miniloader>` -> `rkdeveloptool wl 0x0 <imagem>` -> `rkdeveloptool rd`. Desconecte o cabo OTG USB antes de conectar HDMI.
