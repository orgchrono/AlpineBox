#!/bin/bash
set -euo pipefail

IMG_PATH="${1:-.btv/out/alpinebox-rockchip-rk322x.img}"
if [ ! -f "$IMG_PATH" ]; then
    echo "[check] ERRO: imagem nao encontrada: $IMG_PATH" >&2
    exit 1
fi

MNT_CHK="/mnt/btv_check_root"
LOOP_DEV=""
TMP_DTS=""
FAILS=0

cleanup() {
    set +e
    [ -n "$TMP_DTS" ] && rm -f "$TMP_DTS"
    umount -l "$MNT_CHK" 2>/dev/null || true
    [ -n "$LOOP_DEV" ] && losetup -d "$LOOP_DEV" 2>/dev/null || true
}
trap cleanup EXIT

pass() { echo "[PASS] $1"; }
fail() { echo "[FAIL] $1"; FAILS=$((FAILS + 1)); }

MBR_SIG=$(dd if="$IMG_PATH" bs=1 skip=510 count=2 2>/dev/null | xxd -p || true)
[ "$MBR_SIG" = "55aa" ] && pass "MBR 55aa" || fail "MBR invalido ($MBR_SIG)"

IDB_SIG=$(dd if="$IMG_PATH" bs=512 skip=64 count=1 2>/dev/null | xxd -p -l 4 || true)
if [ "$IDB_SIG" = "3b8cdcfc" ] || [ "$IDB_SIG" = "524b3332" ]; then
    pass "Setor 64 IDB ($IDB_SIG)"
else
    fail "Setor 64 IDB invalido ($IDB_SIG)"
fi

FIT_SIG=$(dd if="$IMG_PATH" bs=512 skip=16384 count=1 2>/dev/null | xxd -p -l 4 || true)
[ "$FIT_SIG" != "00000000" ] && pass "Setor 16384 U-Boot ($FIT_SIG)" || fail "Setor 16384 vazio"

LOOP_DEV=$(losetup -Pf --show -r "$IMG_PATH")
udevadm settle 2>/dev/null || true
mkdir -p "$MNT_CHK"

PART_ROOT="${LOOP_DEV}p1"
[ -b "${LOOP_DEV}p2" ] && PART_ROOT="${LOOP_DEV}p2"
mount -o ro "$PART_ROOT" "$MNT_CHK"

EXT_FILE="$MNT_CHK/extlinux/extlinux.conf"
if [ -f "$EXT_FILE" ] && grep -q "video=HDMI-A-1:" "$EXT_FILE"; then
    pass "extlinux.conf + HDMI force"
else
    fail "extlinux.conf ausente ou sem video=HDMI-A-1:"
fi
if [ -f "$EXT_FILE" ] && grep -q "cma=" "$EXT_FILE" && grep -q "LABEL LinuxTV_Kodi" "$EXT_FILE"; then
    pass "extlinux.conf + cma + LinuxTV boot menu"
else
    fail "extlinux.conf sem cma= ou LABEL LinuxTV_Kodi"
fi

DTB_REL=$(awk '/^[[:space:]]*fdt[[:space:]]+/{sub(/^\//, "", $2); print $2; exit}' "$EXT_FILE" 2>/dev/null || true)
if [ -n "$DTB_REL" ] && [ -f "$MNT_CHK/$DTB_REL" ]; then
    TMP_DTS=$(mktemp /tmp/btv-check-dtb.XXXXXX.dts)
    dtc -I dtb -O dts "$MNT_CHK/$DTB_REL" > "$TMP_DTS" 2>/dev/null || true
    if awk '
        /hdmi@200a0000/ { f=1 }
        f && /status =/ { if ($0 ~ /"okay"/) ok=1; f=0 }
        f && /^\t\};/ { f=0 }
        END { exit (ok ? 0 : 1) }
    ' "$TMP_DTS"; then
        pass "DTB $DTB_REL HDMI okay"
    else
        fail "DTB $DTB_REL sem hdmi@200a0000 status=okay"
    fi
    if awk '
        /^[[:space:]]*gpio-leds[[:space:]]*\{/ || /compatible = "gpio-leds";/ { f=1 }
        f && /default-state = "off";/ { ok=1 }
        f && /^\t\};/ { f=0 }
        END { exit (ok ? 0 : 1) }
    ' "$TMP_DTS"; then
        pass "DTB $DTB_REL gpio-leds default-state=off"
    else
        fail "DTB $DTB_REL sem gpio-leds default-state=off"
    fi
else
    fail "DTB $DTB_REL nao encontrado na imagem"
fi

if [ -x "$MNT_CHK/usr/local/bin/btv-mode-switch" ] && [ -x "$MNT_CHK/usr/local/bin/btv-linuxtv-setup" ]; then
    pass "Scripts LinuxTV (btv-mode-switch + btv-linuxtv-setup) presentes e executaveis"
else
    fail "Scripts LinuxTV ausentes ou sem permissao de execucao"
fi

grep -q "^box:" "$MNT_CHK/etc/passwd" 2>/dev/null && pass "Usuario box em /etc/passwd" || fail "Usuario box ausente"

if grep -qE "^vm\.swappiness=" "$MNT_CHK/etc/sysctl.conf" 2>/dev/null && grep -q "vm.oom_kill_allocating_task=0" "$MNT_CHK/etc/sysctl.conf" 2>/dev/null; then
    pass "sysctl zRAM + oom_kill_allocating_task=0"
else
    fail "sysctl sem vm.swappiness ou vm.oom_kill_allocating_task=0"
fi

if grep -q "btv-autologin" "$MNT_CHK/etc/inittab" 2>/dev/null; then
    pass "inittab usa btv-autologin"
else
    fail "inittab sem btv-autologin"
fi

if [ -f "$MNT_CHK/etc/firefox/policies/policies.json" ] && [ -x "$MNT_CHK/usr/local/bin/btv-open-url" ] && grep -q "dbus-run-session" "$MNT_CHK/etc/btv/xinitrc" 2>/dev/null; then
    pass "Browser policies + btv-open-url + dbus-run-session"
else
    fail "Arquivos criticos do navegador ausentes"
fi

if [ -e "$MNT_CHK/etc/runlevels/boot/btv-performance" ] && [ ! -e "$MNT_CHK/etc/runlevels/default/btv-performance" ]; then
    pass "OpenRC btv-performance apenas em boot"
else
    fail "Conflito OpenRC em btv-performance"
fi

echo "=== Resumo Auditoria: $FAILS falha(s) ==="
[ "$FAILS" -eq 0 ]
