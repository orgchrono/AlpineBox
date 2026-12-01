#!/bin/bash
set -euo pipefail

PLAN_FILE=""
STAGE_DIR=""
TARGET="fusion"
BASE_IMG=""
OUT_IMG=".btv/out/alpinebox-rockchip-rk322x.img"
ROOTFS_DIR="${HOME:-/root}/pmb_work/chroot_rootfs_rockchip-rk322x"
PMOS_IMG="${HOME:-/root}/pmb_export/rockchip-rk322x.img"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --plan) PLAN_FILE="$2"; shift 2 ;;
        --stage) STAGE_DIR="$2"; shift 2 ;;
        --target) TARGET="$2"; shift 2 ;;
        --base-image) BASE_IMG="$2"; shift 2 ;;
        --out) OUT_IMG="$2"; shift 2 ;;
        --rootfs) ROOTFS_DIR="$2"; shift 2 ;;
        *) echo "Argumento desconhecido: $1" >&2; exit 1 ;;
    esac
done

if [ -z "$PLAN_FILE" ] || [ ! -f "$PLAN_FILE" ]; then
    echo "[build] ERRO: --plan build-plan.json obrigatorio." >&2
    exit 1
fi
if [ -z "$STAGE_DIR" ] || [ ! -d "$STAGE_DIR/rootfs" ]; then
    echo "[build] ERRO: --stage com rootfs/ obrigatorio." >&2
    exit 1
fi

for bin in jq losetup parted resize2fs dtc mkimage; do
    if ! command -v "$bin" >/dev/null 2>&1; then
        echo "[build] ERRO: ferramenta Linux ausente: $bin" >&2
        exit 1
    fi
done

mkdir -p "$(dirname "$OUT_IMG")"
MNT_WORK="/mnt/btv_build_work"
MNT_PMOS="/mnt/btv_pmos_ro"
LOOP_DEV=""
LOOP_PMOS=""

cleanup() {
    set +e
    umount -l "$MNT_WORK" 2>/dev/null || true
    umount -l "$MNT_PMOS" 2>/dev/null || true
    [ -n "$LOOP_DEV" ] && losetup -d "$LOOP_DEV" 2>/dev/null || true
    [ -n "$LOOP_PMOS" ] && losetup -d "$LOOP_PMOS" 2>/dev/null || true
}
trap cleanup EXIT

BOARD_ID=$(jq -r '.board.id' "$PLAN_FILE")
BOARD_DTB=$(jq -r '.board.boot.dtb' "$PLAN_FILE")
FALLBACK_DTB=$(jq -r '.board.boot.fallback_dtb' "$PLAN_FILE")
HDMI_MODE=$(jq -r '.board.boot.hdmi_mode' "$PLAN_FILE")
CMA_MB=$(jq -r '.board.boot.cma_mb // 128' "$PLAN_FILE")
UART_EARLYCON=$(jq -r '.board.boot.uart_earlycon' "$PLAN_FILE")
UART_CONSOLE=$(jq -r '.board.boot.uart_console' "$PLAN_FILE")
LED_PROF=$(jq -r '.board.led_profile_name // "led-conf7"' "$PLAN_FILE")
BTV_USER=$(jq -r '.config.device.user' "$PLAN_FILE")
BTV_HOST=$(jq -r '.config.device.hostname' "$PLAN_FILE")
SVC_SYSINIT=$(jq -r '.openrc.sysinit | join(" ")' "$PLAN_FILE")
SVC_BOOT=$(jq -r '.openrc.boot | join(" ")' "$PLAN_FILE")
SVC_DEFAULT=$(jq -r '.openrc.default | join(" ")' "$PLAN_FILE")

echo "[build] Target=$TARGET | Board=$BOARD_ID | DTB=$BOARD_DTB | User=$BTV_USER"

# Compila overlay DTS de LEDs gerado pelo SSOT (se base DTB suportar simbolos)
LED_DTS="$STAGE_DIR/rootfs/etc/btv/btv-leds-overlay.dts"
LED_DTBO="$STAGE_DIR/btv-leds-overlay.dtbo"
if [ -f "$LED_DTS" ]; then
    dtc -@ -I dts -O dtb -o "$LED_DTBO" "$LED_DTS" 2>/dev/null || true
fi

unpack_base_image() {
    local SRC="$1"
    local DST="$2"
    if [ -z "$SRC" ] || [ ! -f "$SRC" ]; then
        echo "[build] ERRO: imagem base nao encontrada: '${SRC:-vazio}'" >&2
        exit 1
    fi
    case "$SRC" in
        *.xz) xz -dc "$SRC" > "$DST" ;;
        *.gz) gzip -dc "$SRC" > "$DST" ;;
        *) cp -f "$SRC" "$DST" ;;
    esac
}

enable_hdmi_in_dtb() {
    local DTB_PATH="$1"
    [ ! -f "$DTB_PATH" ] && return 0
    local TMP_DTS="/tmp/btv_in_$$.dts"
    local TMP_OUT="/tmp/btv_out_$$.dts"
    dtc -I dtb -O dts -o "$TMP_DTS" "$DTB_PATH" 2>/dev/null || return 0
    awk '
        /dwmmc@30020000|mmc@30020000|hdmi@200a0000|hdmi-phy@12030000|phy@12030000|vop@20050000|gpu@20000000|ir@110b0000|ir-receiver|saradc@11060000|adc@11060000|display-subsystem/ {
            in_crit=1
        }
        in_crit && /status = "disabled";/ { sub(/disabled/, "okay"); in_crit=0 }
        in_crit && /^\t};/ { in_crit=0 }
        /compatible = "gpio-leds";/ { in_leds=1 }
        in_leds && /status = "disabled";/ { sub(/disabled/, "okay"); in_leds=0 }
        in_leds && /^\t};/ { in_leds=0 }
        { print }
    ' "$TMP_DTS" > "$TMP_OUT"
    if ! cmp -s "$TMP_DTS" "$TMP_OUT"; then
        dtc -I dts -O dtb -o "$DTB_PATH" "$TMP_OUT" 2>/dev/null || true
    fi
    rm -f "$TMP_DTS" "$TMP_OUT"
}

inject_ssot_stage() {
    local TARGET_ROOT="$1"
    cp -a "$STAGE_DIR/rootfs/." "$TARGET_ROOT/"
    chmod 755 "$TARGET_ROOT/usr/local/bin"/btv-* 2>/dev/null || true
    chmod 755 "$TARGET_ROOT/etc/init.d"/btv-* 2>/dev/null || true
    echo "$BTV_USER ALL=(ALL) NOPASSWD: ALL" > "$TARGET_ROOT/etc/sudoers.d/$BTV_USER"
    chmod 440 "$TARGET_ROOT/etc/sudoers.d/$BTV_USER"

    if [ -f "$TARGET_ROOT/etc/inittab" ]; then
        sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/btv-autologin 38400 tty1 linux|g' "$TARGET_ROOT/etc/inittab"
    fi

    rm -f "$TARGET_ROOT/etc/runlevels/boot/hwclock" \
          "$TARGET_ROOT/etc/runlevels/boot/zram-init" \
          "$TARGET_ROOT/etc/runlevels/default/zram-init" \
          "$TARGET_ROOT/etc/runlevels/boot/postmarketos-zram-swap" \
          "$TARGET_ROOT/etc/runlevels/default/postmarketos-zram-swap" \
          "$TARGET_ROOT/etc/runlevels/default/alsa" \
          "$TARGET_ROOT/etc/runlevels/default/btv-performance" 2>/dev/null || true

    mkdir -p "$TARGET_ROOT/etc/runlevels/sysinit" "$TARGET_ROOT/etc/runlevels/boot" "$TARGET_ROOT/etc/runlevels/default"
    for s in $SVC_SYSINIT; do [ -f "$TARGET_ROOT/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/sysinit/$s"; done
    for s in $SVC_BOOT; do [ -f "$TARGET_ROOT/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/boot/$s"; done
    for s in $SVC_DEFAULT; do [ -f "$TARGET_ROOT/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "$TARGET_ROOT/etc/runlevels/default/$s"; done

    BTV_UID=$(awk -F: -v u="$BTV_USER" '$1==u {print $3; exit}' "$TARGET_ROOT/etc/passwd" 2>/dev/null || true)
    BTV_GID=$(awk -F: -v u="$BTV_USER" '$1==u {print $4; exit}' "$TARGET_ROOT/etc/passwd" 2>/dev/null || true)
    chown -R "${BTV_UID:-1000}:${BTV_GID:-1000}" "$TARGET_ROOT/home/$BTV_USER" 2>/dev/null || true
    find "$TARGET_ROOT/etc/init.d" "$TARGET_ROOT/etc/runlevels" "$TARGET_ROOT/etc/conf.d" -exec touch -d "2025-01-01 00:00:00" {} + 2>/dev/null || true
}

if [ "$TARGET" = "libreelec" ]; then
    unpack_base_image "$BASE_IMG" "$OUT_IMG"
    LOOP_DEV=$(losetup -Pf --show "$OUT_IMG")
    udevadm settle 2>/dev/null || true
    mkdir -p "$MNT_WORK"
    if mount -o rw "${LOOP_DEV}p1" "$MNT_WORK"; then
        [ -f "$MNT_WORK/$BOARD_DTB" ] && enable_hdmi_in_dtb "$MNT_WORK/$BOARD_DTB"
        [ -f "$MNT_WORK/dtb/$BOARD_DTB" ] && enable_hdmi_in_dtb "$MNT_WORK/dtb/$BOARD_DTB"
        if [ -f "$MNT_WORK/extlinux/extlinux.conf" ]; then
            sed -i "s|FDT /.*|FDT /$BOARD_DTB|g; s|fdt /.*|fdt /$BOARD_DTB|g" "$MNT_WORK/extlinux/extlinux.conf"
        fi
        sync
        umount "$MNT_WORK"
    fi
    if [ -b "${LOOP_DEV}p2" ] && mount -o rw "${LOOP_DEV}p2" "$MNT_WORK"; then
        mkdir -p "$MNT_WORK/.config/rc_keymaps" "$MNT_WORK/.config/bin"
        cp -f "$STAGE_DIR/rootfs/etc/rc_keymaps/btv_e9.toml" "$MNT_WORK/.config/rc_keymaps/btv_e9.toml"
        cp -f "$STAGE_DIR/rootfs/usr/local/bin/btv-led-ctl" "$MNT_WORK/.config/bin/btv-led-ctl"
        cp -f "$STAGE_DIR/rootfs/etc/btv/leds.conf" "$MNT_WORK/.config/btv_leds.conf"
        echo "* * btv_e9.toml" > "$MNT_WORK/.config/rc_maps.cfg"
        sync
        umount "$MNT_WORK"
    fi
    echo "[build] Imagem LibreELEC preparada em: $OUT_IMG"
    exit 0
fi

unpack_base_image "$BASE_IMG" "$OUT_IMG"
if [ "$TARGET" = "fusion" ]; then
    truncate -s 2300M "$OUT_IMG"
    parted -s "$OUT_IMG" resizepart 1 100% 2>/dev/null || true
fi

LOOP_DEV=$(losetup -Pf --show "$OUT_IMG")
udevadm settle 2>/dev/null || true
e2fsck -fy "${LOOP_DEV}p1" >/dev/null 2>&1 || true
resize2fs "${LOOP_DEV}p1" >/dev/null 2>&1 || true

mkdir -p "$MNT_WORK"
mount -o rw "${LOOP_DEV}p1" "$MNT_WORK"
ROOT_UUID=$(blkid -s UUID -o value "${LOOP_DEV}p1")

if [ "$TARGET" = "fusion" ]; then
    KEEP_DIR="/tmp/btv_keep_$$"
    rm -rf "$KEEP_DIR" && mkdir -p "$KEEP_DIR/boot" "$KEEP_DIR/modules" "$KEEP_DIR/firmware"
    cp -a "$MNT_WORK/boot/." "$KEEP_DIR/boot/" 2>/dev/null || true
    cp -a "$MNT_WORK/lib/modules/." "$KEEP_DIR/modules/" 2>/dev/null || cp -a "$MNT_WORK/usr/lib/modules/." "$KEEP_DIR/modules/" 2>/dev/null || true
    cp -a "$MNT_WORK/lib/firmware/." "$KEEP_DIR/firmware/" 2>/dev/null || cp -a "$MNT_WORK/usr/lib/firmware/." "$KEEP_DIR/firmware/" 2>/dev/null || true

    for item in "$MNT_WORK"/*; do
        [ "$(basename "$item")" = "lost+found" ] && continue
        rm -rf "$item"
    done

    # Prioriza chroot ROOTFS_DIR atualizado antes da imagem pmOS antiga
    if [ -d "$ROOTFS_DIR/sbin" ]; then
        echo "[build] Copiando rootfs Alpine atualizado de $ROOTFS_DIR..."
        cp -a "$ROOTFS_DIR/." "$MNT_WORK/"
    elif [ -f "$PMOS_IMG" ]; then
        echo "[build] Copiando rootfs Alpine de $PMOS_IMG (p2)..."
        LOOP_PMOS=$(losetup -Pf --show -r "$PMOS_IMG")
        mkdir -p "$MNT_PMOS"
        mount -o ro "${LOOP_PMOS}p2" "$MNT_PMOS"
        cp -a "$MNT_PMOS/." "$MNT_WORK/"
        umount "$MNT_PMOS"
        losetup -d "$LOOP_PMOS"
        LOOP_PMOS=""
    else
        echo "[build] ERRO: nenhum rootfs Alpine encontrado ($ROOTFS_DIR ou $PMOS_IMG)." >&2
        exit 1
    fi

    mkdir -p "$MNT_WORK/boot" "$MNT_WORK/lib/modules" "$MNT_WORK/lib/firmware"
    cp -a "$KEEP_DIR/boot/." "$MNT_WORK/boot/"
    cp -a "$KEEP_DIR/modules/." "$MNT_WORK/lib/modules/"
    cp -rn "$KEEP_DIR/firmware/." "$MNT_WORK/lib/firmware/" 2>/dev/null || true
    rm -rf "$KEEP_DIR"

    find "$MNT_WORK/lib/modules" -name "*.ko.xz" -exec xz -d {} + 2>/dev/null || true
    for kdir in "$MNT_WORK"/lib/modules/*; do
        [ -d "$kdir" ] && depmod -b "$MNT_WORK" "$(basename "$kdir")" 2>/dev/null || true
    done

    K_BIN=$(find "$MNT_WORK/boot" -maxdepth 1 \( -name "vmlinuz-*" -o -name "Image" \) | head -n 1 || true)
    I_BIN=$(find "$MNT_WORK/boot" -maxdepth 1 -name "initrd.img-*" | head -n 1 || true)
    [ -n "$K_BIN" ] && cp -L -f "$K_BIN" "$MNT_WORK/vmlinuz"
    [ -n "$I_BIN" ] && cp -L -f "$I_BIN" "$MNT_WORK/initramfs"
fi

# DTB + Overlays (inclui btv-leds-overlay.dtbo se compilado)
DTB_SRC=$(find "$MNT_WORK/boot" -name "$BOARD_DTB" | head -n 1 || true)
if [ -n "$DTB_SRC" ]; then
    OV_DIR="$(dirname "$DTB_SRC")/overlays"
    OV_ARGS=()
    [ -f "$OV_DIR/rk322x-emmc.dtbo" ] && OV_ARGS+=("$OV_DIR/rk322x-emmc.dtbo")
    [ -f "$OV_DIR/rk322x-${LED_PROF}.dtbo" ] && OV_ARGS+=("$OV_DIR/rk322x-${LED_PROF}.dtbo")
    [ -f "$LED_DTBO" ] && cp -f "$LED_DTBO" "$OV_DIR/btv-leds-overlay.dtbo" 2>/dev/null || true
    if [ "${#OV_ARGS[@]}" -gt 0 ]; then
        fdtoverlay -i "$DTB_SRC" -o "${DTB_SRC}.merged" "${OV_ARGS[@]}" 2>/dev/null && mv -f "${DTB_SRC}.merged" "$DTB_SRC" || true
    fi
    enable_hdmi_in_dtb "$DTB_SRC"
    cp -f "$DTB_SRC" "$MNT_WORK/$BOARD_DTB"
    cp -f "$DTB_SRC" "$MNT_WORK/boot/$BOARD_DTB"
fi

CMDLINE="net.ifnames=0 biosdevname=0 earlycon=$UART_EARLYCON console=$UART_CONSOLE console=tty1 root=UUID=$ROOT_UUID rootfstype=ext4 rootwait rw init=/sbin/init $HDMI_MODE cma=${CMA_MB}M fbcon=map:0 loglevel=4"
mkdir -p "$MNT_WORK/extlinux" "$MNT_WORK/boot/extlinux"
if [ -f "$STAGE_DIR/extlinux.conf.sample" ]; then
	sed "s|\${ROOT_UUID}|$ROOT_UUID|g" "$STAGE_DIR/extlinux.conf.sample" > "$MNT_WORK/extlinux/extlinux.conf"
else
	cat << EOF_EXT > "$MNT_WORK/extlinux/extlinux.conf"
MENU TITLE AlpineBox / LinuxTV Boot Menu
PROMPT 1
TIMEOUT 50
DEFAULT AlpineBox_Desktop

LABEL AlpineBox_Desktop
	MENU LABEL AlpineBox Desktop (E16 + Hub)
	kernel /vmlinuz
	fdt /$BOARD_DTB
	initrd /initramfs
	append $CMDLINE btv.mode=desktop

LABEL LinuxTV_Kodi
	MENU LABEL LinuxTV (Kodi GBM + Mali-400)
	kernel /vmlinuz
	fdt /$BOARD_DTB
	initrd /initramfs
	append $CMDLINE btv.mode=linuxtv

LABEL AlpineBox_Recovery
	MENU LABEL AlpineBox Recovery (Fallback DTB)
	kernel /vmlinuz
	fdt /$FALLBACK_DTB
	initrd /initramfs
	append $CMDLINE btv.mode=desktop
EOF_EXT
fi
cp -f "$MNT_WORK/extlinux/extlinux.conf" "$MNT_WORK/boot/extlinux/extlinux.conf"

cat << EOF_FSTAB > "$MNT_WORK/etc/fstab"
UUID=$ROOT_UUID	/	ext4	defaults,noatime,commit=60,errors=remount-ro	0	1
tmpfs	/tmp	tmpfs	defaults,nosuid,nodev	0	0
EOF_FSTAB

inject_ssot_stage "$MNT_WORK"
sync
umount "$MNT_WORK"
losetup -d "$LOOP_DEV"
LOOP_DEV=""

echo "[build] Imagem '$TARGET' pronta em: $OUT_IMG"
