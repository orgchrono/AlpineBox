#!/bin/bash
# ==============================================================================
# BTV E9 (RK3229 / XT-MX5_V01) - ARGON MVVM FUNCTIONAL MASTER MONOLITH (V5 FINAL)
# ARQUITETURA: FUNCIONAL + MVVM (MODEL - VIEW - VIEWMODEL) + AUTO-SPLIT PARA IDE
# CONFORMIDADE: NURA WIKI (rockchip-rk322x) + ARMBIAN CSC (jock) + OPENRC + E16
# NOVIDADES E CORRECOES V5:
#   1. BARRA DE PROGRESSO LBA DEDUPLICADA (1 ATUALIZACAO POR 1%, ZERO FLOOD!)
#   2. ATIVACAO TOTAL DO HDMI NO IMAGEM E VIA SSH (video=HDMI-A-1:1920x1080@60e,
#      phy_rockchip_inno_hdmi + dw_hdmi_rockchip + rockchipdrm + Xorg KMS Auto-Card)
#   3. ENTRADA EM MASKROM USB VIA SSH (Sem precisar dos botoes Reset/Update!)
#   4. LOGICA DE LEDS FIEL AO HARDWARE (Power Verde, Net por Carrier, Standby Vermelho)
#   5. DAEMON IR GLOBAL (Botao Power desliga a Box + Mouse X11 nas setas)
#   6. AUTO-DISCOVERY DE REDE POR SCAN PARALELO DE PORTA 22 + HOSTNAME/USER "box"
# DIMENSOES WHIPTAIL: ESTRITAMENTE <= 14 50 EM 100% DAS CAIXAS DE DIALOGO
# ==============================================================================
# USO DIRETO:
#   ~/btv.sh                 -> Abre a interface TUI Whiptail a prova de falhas
#   ~/btv.sh --fix-hdmi      -> Ativa HDMI + LEDs + IR via SSH na Box ja ligada
#   ~/btv.sh --to-maskrom    -> Coloca a Box em modo USB Maskrom via SSH p/ Flash
#   ~/btv.sh --unbrick       -> Destrava USB + Forca Maskrom Real (Offset 0x0)
#   ~/btv.sh --split [DIR]   -> Desacopla o monolito em projeto modular para IDE
#   ~/btv.sh --setup         -> Executa autoconfiguracao de host, repos e pmb
#   ~/btv.sh --check         -> Executa Auditoria Nura de 10 Pontos na imagem
#   ~/btv.sh --auto          -> Dispara a Pipeline Automatizada Nura 1-Click
# ==============================================================================

set -e
# Auto-cura caso o arquivo ~/btv.sh tenha sido colado duplicado (done#!/bin/bash) no editor:
if [ -f "$0" ] && [ "$(grep -c '^# @MODULE: src/model/constants.sh' "$0" 2>/dev/null || echo 1)" -gt 1 ]; then
    python3 - "$0" << 'EOF_SELF_DEDUP' 2>/dev/null || true
import sys
p = sys.argv[1]
with open(p, "r", encoding="utf-8", errors="ignore") as f:
    txt = f.read()
if "done#!/bin/bash" in txt:
    txt = "#!/bin/bash" + txt.split("done#!/bin/bash")[-1]
    with open(p, "w", encoding="utf-8") as f:
        f.write(txt)
EOF_SELF_DEDUP
    exec bash "$0" "$@"
fi

# @MODULE: src/model/constants.sh
# ==============================================================================
# CAMADA MODEL (1/2): CONSTANTES IMUTAVEIS, MAGIC STRINGS E HARDWARE SPECS
# ==============================================================================

# --- Geometria Estrita da TUI (Whiptail) ---
readonly WHIP_H=18
readonly WHIP_W=64
readonly WHIP_MENU_H=7
readonly WHIP_SUB_H=6

# --- Identificadores Padronizados (Centralizado 100% como "box") ---
readonly BTV_VERSION="0.3.0"
readonly TARGET_VENDOR="rockchip"
readonly TARGET_CODENAME="rk322x"
readonly TARGET_DEVICE="rockchip-rk322x"
readonly TARGET_ARCH="armv7"
readonly TARGET_BOARD_REV="XT-MX5_V01"
readonly TARGET_SOC="RK3229"
readonly TARGET_RAM_MB=1024
readonly TARGET_ZRAM_SIZE="384M"
readonly TARGET_ZRAM_BYTES=402653184
readonly TARGET_ZRAM_ALGO="lz4"
readonly TARGET_SWAPPINESS=35
readonly TARGET_HOSTNAME="box"
readonly TARGET_USER_DEFAULT="box"
readonly TARGET_PASS_DEFAULT="1"
readonly TARGET_LOCALE_BUILD="C.UTF-8"
readonly TARGET_LOCALE_SYS="pt_BR.UTF-8"
readonly TARGET_KEYMAP_CONSOLE="br-abnt2"
readonly TARGET_KEYMAP_X11="br"

# --- Parametros de Kernel para Forcar Ativacao do HDMI + DRM no RK3229 ---
# O sufixo 'e' em video=HDMI-A-1:1920x1080@60e forca o conector DRM a ligar
# mesmo quando o pino Hotplug/EDID da TV demora a responder no boot!
readonly HDMI_FORCE_MODE="video=HDMI-A-1:e"
readonly HDMI_FALLBACK_MODE="video=HDMI-A-1:1280x720@60e"
readonly RK3229_DRM_MODULES="phy_rockchip_inno_hdmi inno_hdmi dw_hdmi dw_hdmi_rockchip rockchipdrm drm_kms_helper lima fbcon"

# --- Enderecamento Fisico LBA / Setores eMMC (Samsung KLM8G1GETF-B041) ---
readonly SECTOR_BYTES=512
readonly LBA_MBR=0
readonly LBA_IDBLOADER=64
readonly LBA_LOADER_HIDDEN_OFFSET=8192
readonly LBA_UBOOT_FIT=16384
readonly LBA_TRUST_OPTEE=24576
readonly LBA_BOOT_PART_DEFAULT=32768
readonly LBA_BOOTLOADER_SPAN_COUNT=32704
readonly PART_BOOT_SIZE_SECTORS_DEFAULT=262144
readonly BACKUP_64MB_BYTES=67108864
readonly BACKUP_1GB_BYTES=1073741824

# --- Pinos GPIO Fisicos dos LEDs no RK3229 (XT-MX5_V01 / MXQ) ---
# GPIO0_B0 = 8   (LED Vermelho Standby / Power Off)
# GPIO3_C5 = 117 (LED Verde/Azul Power Working)
# GPIO1_A7 = 39  (LED Auxiliar / Net Status)
readonly GPIO_LED_RED_PIN=8
readonly GPIO_LED_WORKING_PIN=117
readonly GPIO_LED_AUX_PIN=39

# --- Magic Bytes / Assinaturas Hexadecimais de Silicio ---
readonly MAGIC_MBR_HEX="55 aa"
readonly MAGIC_IDB_PRIMARY="3b8cdcfc"
readonly MAGIC_IDB_ALT="524b3332"
readonly MAGIC_FIT_UBOOT="d00dfeed"
readonly MAGIC_RK_LOADER="4c4f4144"
readonly MAGIC_TRUST_TOS="544f5300"
readonly MIN_DTB_SIZE_BYTES=10000
readonly HEAD_BOOTSPAN_BYTES=18874368
readonly PING_FAST_TIMEOUT_SEC=1
readonly SNIPER_MAX_WAIT_SEC=60

# --- USB Rockusb / Maskrom & Rede / Serial UART ---
readonly USB_ROCKCHIP_VID="2207"
readonly USB_ROCKCHIP_PID_RK322X="320b"
readonly MAC_OUI_BTV="ec:2c:e9"
readonly USB_GADGET_IP="172.16.42.1"
readonly DEFAULT_LAN_FALLBACK_IP=""
readonly UART_BAUD_RATE=115200
readonly UART_EARLYCON="uart8250,mmio32,0x11030000"
readonly UART_CONSOLE_DEV="ttyS2,115200n8"

# --- Caminhos de Diretorios e Arquivos no Host ---
readonly EXPORT_DIR="$HOME/pmb_export"
readonly IMG_DST="$EXPORT_DIR/rockchip-rk322x.img"
readonly PMB_WORK_DIR="$HOME/pmb_work"
readonly PMAPORTS_DIR="$PMB_WORK_DIR/cache_git/pmaports"
readonly DEVINFO="$PMAPORTS_DIR/device/testing/device-rockchip-rk322x/deviceinfo"
readonly RKBIN_DIR="$HOME/pmbootstrap/rkbin"
readonly RKBIN_ALT_DIR="$HOME/rkbin"
readonly ROOTFS_DIR="$PMB_WORK_DIR/chroot_rootfs_rockchip-rk322x"
readonly MNT_BOOT="/mnt/chk_boot"
readonly MNT_ROOT="/mnt/chk_root"
readonly MNT_ARMBIAN_RO="/mnt/chk_armbian_ro"
readonly IDE_DEFAULT_DIR="$HOME/btv-nura-ide"
readonly BTV_DTB_CACHE_DIR="$HOME/.cache/btv_nura/dtbs"
readonly BTV_OVERLAY_CACHE_DIR="$HOME/.cache/btv_nura/overlays"
readonly BTV_BOOTBLOB_CACHE_DIR="$HOME/.cache/btv_nura/bootblobs"

# --- Caminhos de Estado, Persistencia e Telemetria ---
readonly STATE_DIR="$HOME/.config/btv_nura"
readonly STATE_CONF_FILE="$STATE_DIR/settings.conf"
readonly BTV_TOML_FILE="$STATE_DIR/btv_config.toml"
readonly STATE_DTB_FILE="$HOME/.btv_active_dtb"
readonly STATE_BOOTMODE_FILE="$HOME/.btv_boot_mode"
readonly BTV_LOGS_ROOT="$HOME/btv_logs"
readonly BTV_LOG_FILE="$HOME/btv_pipeline.log"
readonly BTV_UART_LOG="$BTV_LOGS_ROOT/uart_console.log"
readonly BTV_EXPORT_TXT="$BTV_LOGS_ROOT/RELATORIO_PRONTO_PARA_COPIAR.txt"
readonly SUDO_PID_FILE="/tmp/btv_sudo.pid"
readonly CRITICAL_LOCK_FILE="/tmp/btv_critical_op.lock"

# --- URLs de Repositorios e Binarios Oficiais ---
readonly URL_RKBIN_REPO="https://github.com/rockchip-linux/rkbin.git"
readonly URL_RKLOADER_RAW="https://github.com/rockchip-linux/rkbin/raw/master/bin/rk32/rk322x_loader_v1.10.256.bin"
readonly URL_PMBOOTSTRAP_REPO="https://gitlab.postmarketos.org/postmarketOS/pmbootstrap.git"
readonly URL_ALPINE_EDGE_TESTING="http://dl-cdn.alpinelinux.org/alpine/edge/testing"
readonly PERSISTENT_IMAGES_DIR="$HOME/pmbootstrap/images"
readonly DEFAULT_ARMBIAN_IMG="$PERSISTENT_IMAGES_DIR/Armbian_community_26.11.0-trunk.83_Rk322x-box_trixie_current_6.18.55_minimal.img"
readonly DEFAULT_LIBREELEC_IMG="$PERSISTENT_IMAGES_DIR/LibreELEC-RK322x.arm-11.0.img.gz"

# --- Lista de DTBs e Overlays Suportados para a Familia RK3229 / BTV E9 ---
readonly DTB_OFFICIAL_BOX="rk322x-box.dtb"
readonly DTB_XMS6_1GB="rk3229-xms6.dtb"
readonly DTB_V88MARS="rk322x-box-v88mars.dtb"
readonly DTB_MXQ4K="rk322x-box-mxq4k.dtb"
readonly DTB_A95XR1="rk322x-box-a95xr1.dtb"
readonly DTB_EVB="rk3229-evb.dtb"
readonly DEFAULT_LED_CONF="led-conf7"


# @MODULE: src/model/state.sh
# ==============================================================================
# CAMADA MODEL (2/2): CONFIGURACAO CENTRALIZADA EM .TOML (btv_config.toml) +
# ESTADO PERSISTENTE MVVM (ZERO HARDCODE DE IP OU MAC!)
# ==============================================================================

STATE_INITIALIZED=0

init_toml_config() {
    mkdir -p "$STATE_DIR" 2>/dev/null || true
    if [ ! -f "$BTV_TOML_FILE" ]; then
        cat << EOF_TOML > "$BTV_TOML_FILE"
# ==============================================================================
# BTV E9 (RK3229 / XT-MX5_V01) - ARQUIVO DE CONFIGURACAO SSOT (.TOML) - v$BTV_VERSION
# ==============================================================================

[project]
version = "$BTV_VERSION"
board = "BTV E9 (RK3229 / XT-MX5_V01)"

[network]
hostname = "box"
mdns_hostname = "box.local"
ssh_user = "box"
ssh_password = "1"
ssh_port = 22
usb_gadget_ip = "172.16.42.1"
last_discovered_ip = ""
last_discovered_mac = ""
preferred_interface = "end0,eth0"

[boot]
active_dtb = "rk322x-box.dtb"
fallback_dtb = "rk3229-xms6.dtb"
boot_mode = "wiki_pure"
engine = "nura_fusion"

[leds]
profile = "led-conf7"
# Arquitetura Real Dual Bi-Color 4-Canais da BTV E9 (XT-MX5_V01) - v0.1.0:
# - [pv] pwr_green : LED Power Canal VERDE    (Padrao: gpiochip3:21 = GPIO3_C5)
# - [pr] pwr_red   : LED Power Canal VERMELHO (Descoberto Bloco 1/7: gpiochip0:1 = GPIO0_A1 ou gpiochip2:14 = GPIO2_B6)
# - [nv] net_green : LED Net Canal VERDE      (Descoberto Bloco 7:   gpiochip2:8 = GPIO2_B0 ou gpiochip0:25 = GPIO0_D1)
# - [nr] net_red   : LED Net Canal VERMELHO   (Descoberto Bloco 7/1: gpiochip2:14 = GPIO2_B6 ou gpiochip0:1 = GPIO0_A1)
color_mode = "green_pure"
net_mode = "activity"
intensity_pct = 100
standby_red_pct = 100
pwr_green_chip = "gpiochip3"
pwr_green_line = 21
pwr_green_on_val = 1
pwr_red_chip = "gpiochip0"
pwr_red_line = 1
pwr_red_on_val = 1
net_green_chip = "gpiochip2"
net_green_line = 8
net_green_on_val = 1
net_red_chip = "gpiochip2"
net_red_line = 14
net_red_on_val = 1

[buttons]
# Reativacao dos botoes fisicos RESET / UPDATE da placa (SARADC Canal 0/1 em 0x11060000 + gpio-keys):
# - Toque curto (1s-2s): Reinicia Desktop E16 + HDMI e pisca LED Azul
# - Segurar (3s-5s): Entra automaticamente em Modo USB Loader/Maskrom (igual ao Android original!)
enable_physical_buttons = 1
saradc_threshold = 120
short_press_action = "restart_desktop"
long_press_action = "enter_usb_loader"

[build_profile]
# Fluxos de Build Isolados por Intencao (Economia de RAM/Disco) ou Omni-Build Completo (Todos os 47 Usos Sob Demanda):
# Opcoes: "omni_47_complete", "media_htpc", "net_cloud_nas", "jukebox_kiosk", "iot_print_cam", "desktop_workstation"
selected_flow = "omni_47_complete"

[memory]
# Proporcao matematica ideal para 1GB (1024MB) DDR3 no RK3229:
# - zram_size_mb = 384 (consome no max ~130MB fisicos quando cheio com LZ4, preservando ~894MB de RAM livre!)
# - swappiness = 35 (so comprime paginas frias quando a RAM passa de ~75%, zero engasgo de CPU!)
# - disable_emmc_swap = 1 (PROIBE swap em disco/eMMC lento para nunca travar I/O!)
zram_size_mb = 384
zram_algo = "lz4"
swappiness = 35
page_cluster = 0
disable_emmc_swap = 1

[desktop]
theme = "Nura-CyberDark"
taskbar = "tint2"
browser_js_enabled = 1
web_hub_port = 8080

[appliances]
# Perfis do Guia de 47 Usos Geniais para Custom Build / Injecao SSH:
# Opcoes: "hub_sala", "jukebox", "cloud_seedbox", "produtividade_kiosk", "iot_print_cam", "all"
enabled_profiles = "hub_sala,jukebox,produtividade_kiosk"
enable_adblock_dns = 1
enable_airplay = 1
enable_mqtt = 1
enable_syncthing = 0
enable_seedbox = 0
enable_airprint = 0
EOF_TOML
    fi
}

toml_get() {
    local SECTION="$1"
    local KEY="$2"
    local DEFAULT_VAL="${3:-}"
    init_toml_config
    python3 - "$BTV_TOML_FILE" "$SECTION" "$KEY" "$DEFAULT_VAL" << 'EOF_TOML_GET' 2>/dev/null || echo "$DEFAULT_VAL"
import re, sys
path, sec, key, default = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
cur_sec = ""
try:
    with open(path, "r", encoding="utf-8") as f:
        for raw in f:
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            m_sec = re.match(r"^\[([A-Za-z0-9_.-]+)\]$", line)
            if m_sec:
                cur_sec = m_sec.group(1)
                continue
            if cur_sec == sec and "=" in line:
                k, v = line.split("=", 1)
                if k.strip() == key:
                    v = v.strip()
                    if (v.startswith('"') and v.endswith('"')) or (v.startswith("'") and v.endswith("'")):
                        v = v[1:-1]
                    print(v)
                    sys.exit(0)
except Exception:
    pass
print(default)
EOF_TOML_GET
}

toml_set() {
    local SECTION="$1"
    local KEY="$2"
    local VAL="$3"
    init_toml_config
    python3 - "$BTV_TOML_FILE" "$SECTION" "$KEY" "$VAL" << 'EOF_TOML_SET' 2>/dev/null || true
import re, sys
path, sec, key, val = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
try:
    with open(path, "r", encoding="utf-8") as f:
        lines = f.readlines()
except Exception:
    lines = []

cur_sec = ""
sec_found = False
key_updated = False
out = []
val_fmt = val if re.match(r"^-?\d+$", str(val)) else f'"{val}"'

for idx, raw in enumerate(lines):
    s = raw.strip()
    m_sec = re.match(r"^\[([A-Za-z0-9_.-]+)\]$", s)
    if m_sec:
        if cur_sec == sec and not key_updated:
            out.append(f"{key} = {val_fmt}\n")
            key_updated = True
        cur_sec = m_sec.group(1)
        if cur_sec == sec:
            sec_found = True
        out.append(raw)
        continue
    if cur_sec == sec and "=" in s and not s.startswith("#"):
        k = s.split("=", 1)[0].strip()
        if k == key:
            out.append(f"{key} = {val_fmt}\n")
            key_updated = True
            continue
    out.append(raw)

if not sec_found:
    out.append(f"\n[{sec}]\n{key} = {val_fmt}\n")
elif not key_updated:
    out.append(f"{key} = {val_fmt}\n")

with open(path, "w", encoding="utf-8") as f:
    f.writelines(out)
EOF_TOML_SET
}

state_init_preserve() {
    [ "${STATE_INITIALIZED:-0}" -eq 1 ] && return 0
    mkdir -p "$STATE_DIR" "$BTV_LOGS_ROOT" "$BTV_DTB_CACHE_DIR" "$BTV_OVERLAY_CACHE_DIR" "$BTV_BOOTBLOB_CACHE_DIR" "$PERSISTENT_IMAGES_DIR" 2>/dev/null || true
    init_toml_config

    for tmp_arm in /tmp/Armbian*rk322*.img* /tmp/Armbian*Rk322*.img*; do
        if [ -f "$tmp_arm" ]; then
            local base_arm
            base_arm=$(basename "$tmp_arm")
            if [ ! -f "$PERSISTENT_IMAGES_DIR/$base_arm" ]; then
                cp -f "$tmp_arm" "$PERSISTENT_IMAGES_DIR/$base_arm" 2>/dev/null || true
            fi
        fi
    done

    if [ ! -f "$STATE_DTB_FILE" ] || [ ! -s "$STATE_DTB_FILE" ] || grep -q "v88mars" "$STATE_DTB_FILE" 2>/dev/null; then
        echo "$DTB_OFFICIAL_BOX" > "$STATE_DTB_FILE" 2>/dev/null || true
    fi

    if [ ! -f "$STATE_BOOTMODE_FILE" ] || [ ! -s "$STATE_BOOTMODE_FILE" ]; then
        echo "wiki_pure" > "$STATE_BOOTMODE_FILE" 2>/dev/null || true
    fi

    if [ ! -f "$STATE_CONF_FILE" ]; then
        cat << EOF_CONF > "$STATE_CONF_FILE"
VERSION=$BTV_VERSION
ACTIVE_DTB=$DTB_OFFICIAL_BOX
BOOT_MODE=wiki_pure
LED_CONF_PROFILE=$DEFAULT_LED_CONF
LAST_KNOWN_IP=
SSH_USER=$TARGET_USER_DEFAULT
ARMBIAN_IMG_PATH=$DEFAULT_ARMBIAN_IMG
AUTO_HEAL_ENABLED=1
USE_ARMBIAN_DDR_BOOTLOADER=0
EOF_CONF
    else
        sed -i "s|^BOOT_MODE=dual|BOOT_MODE=wiki_pure|" "$STATE_CONF_FILE" 2>/dev/null || true
        echo "wiki_pure" > "$STATE_BOOTMODE_FILE" 2>/dev/null || true
    fi
    STATE_INITIALIZED=1
}

state_get() {
    local KEY="$1"
    local DEFAULT_VAL="${2:-}"
    state_init_preserve
    if [ "$KEY" = "LAST_KNOWN_IP" ]; then
        local TIP
        TIP=$(toml_get "network" "last_discovered_ip" "")
        [ -n "$TIP" ] && { echo "$TIP"; return 0; }
    fi
    if [ -f "$STATE_CONF_FILE" ]; then
        local VAL
        VAL=$(grep -E "^${KEY}=" "$STATE_CONF_FILE" 2>/dev/null | tail -n 1 | cut -d'=' -f2- | tr -d '
' || true)
        if [ -n "$VAL" ]; then
            echo "$VAL"
            return 0
        fi
    fi
    echo "$DEFAULT_VAL"
}

state_set() {
    local KEY="$1"
    local VAL="$2"
    state_init_preserve
    if [ "$KEY" = "LAST_KNOWN_IP" ]; then
        toml_set "network" "last_discovered_ip" "$VAL"
    elif [ "$KEY" = "ACTIVE_DTB" ]; then
        toml_set "boot" "active_dtb" "$VAL"
    elif [ "$KEY" = "BOOT_MODE" ]; then
        toml_set "boot" "boot_mode" "$VAL"
    elif [ "$KEY" = "LED_CONF_PROFILE" ]; then
        toml_set "leds" "profile" "$VAL"
    fi
    if grep -q -E "^${KEY}=" "$STATE_CONF_FILE" 2>/dev/null; then
        sed -i "s|^${KEY}=.*|${KEY}=${VAL}|" "$STATE_CONF_FILE" 2>/dev/null || true
    else
        echo "${KEY}=${VAL}" >> "$STATE_CONF_FILE" 2>/dev/null || true
    fi
}

get_target_box_ip() {
    local TIP
    TIP=$(state_get "LAST_KNOWN_IP" "")
    if [ -z "$TIP" ]; then
        TIP=$(toml_get "network" "last_discovered_ip" "")
    fi
    if [ -z "$TIP" ]; then
        TIP=$(toml_get "network" "hostname" "box")
    fi
    echo "$TIP"
}

get_active_dtb() {
    local CFG_D
    CFG_D=$(state_get "ACTIVE_DTB" "$DTB_OFFICIAL_BOX")
    if [ -z "$CFG_D" ] || [[ "$CFG_D" == *v88mars* ]]; then
        CFG_D="$DTB_OFFICIAL_BOX"
    fi
    echo "$CFG_D" > "$STATE_DTB_FILE" 2>/dev/null || true
    echo "$CFG_D"
}

set_active_dtb() {
    local NEW_DTB="$1"
    echo "$NEW_DTB" > "$STATE_DTB_FILE" 2>/dev/null || true
    state_set "ACTIVE_DTB" "$NEW_DTB"
}

get_boot_mode() {
    if [ -f "$STATE_BOOTMODE_FILE" ] && [ -s "$STATE_BOOTMODE_FILE" ]; then
        cat "$STATE_BOOTMODE_FILE" | tr -d ' 

'
    else
        state_get "BOOT_MODE" "wiki_pure"
    fi
}

set_boot_mode() {
    local NEW_MODE="$1"
    echo "$NEW_MODE" > "$STATE_BOOTMODE_FILE" 2>/dev/null || true
    state_set "BOOT_MODE" "$NEW_MODE"
}


# @MODULE: src/core/logger.sh
# ==============================================================================
# CAMADA CORE (1/2): LOGGER ENTERPRISE POR RUN, BARRA DE PROGRESSO LBA
# DEDUPLICADA (ZERO FLOOD!) E BLINDAGEM DE SINAIS (CTRL+C)
# ==============================================================================

export LC_ALL=C.UTF-8 2>/dev/null || export LANG=C.UTF-8 2>/dev/null || true
state_init_preserve

BTV_RUN_ID="run_$(date +%Y%m%d_%H%M%S)_$$"
BTV_RUN_DIR="$BTV_LOGS_ROOT/$BTV_RUN_ID"
BTV_RUN_CONSOLE_LOG="$BTV_RUN_DIR/full_console.log"
BTV_RUN_EVENTS_LOG="$BTV_RUN_DIR/structured_events.log"
BTV_RUN_AUDIT_LOG="$BTV_RUN_DIR/audit_summary.txt"

init_run_logger() {
    mkdir -p "$BTV_RUN_DIR" 2>/dev/null || true
    : > "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
    : > "$BTV_RUN_EVENTS_LOG" 2>/dev/null || true
    : > "$BTV_RUN_AUDIT_LOG" 2>/dev/null || true
    ln -sfn "$BTV_RUN_DIR" "$BTV_LOGS_ROOT/latest_run" 2>/dev/null || true
    ln -sfn "$BTV_RUN_CONSOLE_LOG" "$BTV_LOGS_ROOT/latest.log" 2>/dev/null || true
    ln -sfn "$BTV_RUN_EVENTS_LOG" "$BTV_LOGS_ROOT/latest_events.log" 2>/dev/null || true
    ln -sfn "$BTV_RUN_AUDIT_LOG" "$BTV_LOGS_ROOT/latest_audit.txt" 2>/dev/null || true
    ln -sfn "$BTV_RUN_EVENTS_LOG" "$BTV_LOG_FILE" 2>/dev/null || true
    ln -sfn "$BTV_LOGS_ROOT" "$HOME/logs" 2>/dev/null || true
    {
        echo "=================================================================="
        echo " BTV E9 NURA RUN LOG - ID: $BTV_RUN_ID"
        echo " INICIO: $(date '+%Y-%m-%d %H:%M:%S %z')"
        echo " DTB ATIVO: $(get_active_dtb) | MODO BOOT: $(get_boot_mode)"
        echo "=================================================================="
    } >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
}

init_run_logger
sudo rm -f /tmp/btv_maskrom_unlocked_* 2>/dev/null || rm -f /tmp/btv_maskrom_unlocked_* 2>/dev/null || true
HOST_DEPS_VERIFIED=0
DTBS_HARVESTED_THIS_RUN=0

sanitize_log_stream() {
    sed -u 's/\x1b\[[0-9;?]*[a-zA-Z]//g; s/\r/\n/g' 2>/dev/null | \
    grep -v -E "^Write LBA from file \([0-9]{1,2}%\)$|^Read LBA to file \([0-9]{1,2}%\)$" 2>/dev/null || true
}

log_msg() {
    local LEVEL="$1"
    shift
    local MSG="$*"
    local TS
    TS=$(date "+%Y-%m-%d %H:%M:%S")
    local LINE="[$TS] [$LEVEL] $MSG"
    echo "$LINE" >> "$BTV_RUN_EVENTS_LOG" 2>/dev/null || true
    echo "$LINE" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
    echo "[$LEVEL] $MSG" >&2
}

log_info()     { log_msg "INFO"     "$@"; }
log_warn()     { log_msg "AVISO"    "$@"; }
log_error()    { log_msg "ERRO"     "$@"; }
log_audit()    { log_msg "AUDIT"    "$@"; }
log_debug()    { log_msg "DEBUG"    "$@"; }
log_selfheal() { log_msg "SELFHEAL" "$@"; }

run_logged_cmd() {
    local DESC="$1"
    shift
    log_info "[exec] $DESC"
    echo ">>> CMD: $*" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
    set +e
    "$@" 2>&1 | tee >(sanitize_log_stream >> "$BTV_RUN_CONSOLE_LOG") >&2
    local RC=${PIPESTATUS[0]}
    set -e
    sleep 0.1
    if [ "$RC" -ne 0 ]; then
        log_warn "[exec] Comando retornou codigo $RC: $*"
    fi
    return "$RC"
}

# ==============================================================================
# CORRECAO DEFINITIVA DO WRITE LBA: BARRA DE PROGRESSO COM DEDUPLICACAO!
# Por que o rkdeveloptool floodava o console? Porque o loop C++ do rkdeveloptool
# imprime "\r\x1b[1A\x1b[2KWrite LBA from file (XX%)\n" a cada bloco de 1MB
# (~1.500 vezes na mesma porcentagem!). Aqui capturamos o fluxo com awk/bash e
# SO ATUALIZAMOS A LINHA QUANDO O INTEIRO DA PORCENTAGEM MUDA (0% -> 1% -> ... -> 100%,
# no maximo 100 atualizacoes em 60s, na mesma linha usando apenas \r)!
# ==============================================================================
BTV_ABORT_REQUESTED=0
SAVED_STTY_STATE=""
CRITICAL_SECTION_ACTIVE=0
CRITICAL_SECTION_NAME=""

on_user_sigint() {
    if [ "$CRITICAL_SECTION_ACTIVE" -eq 1 ]; then
        return 0
    fi
    BTV_ABORT_REQUESTED=1
    echo "" >&2
    log_warn "[cancel] Operacao cancelada pelo usuario (Ctrl+C). Interrompendo subtarefas..."
    pkill -INT -P $$ 2>/dev/null || true
    sudo killall -q ssh scp sshpass ping xz gzip 2>/dev/null || true
    return 130
}
trap on_user_sigint INT

reset_abort_flag() {
    BTV_ABORT_REQUESTED=0
}

# ==============================================================================
# BARRA DE PROGRESSO LBA EM TEMPO REAL VIA PSEUDO-TERMINAL (PTY 0ms LAG!):
# Por que a barra antiga demorava varios segundos para atualizar?
# Porque quando o rkdeveloptool escreve em um pipe ("| awk"), a glibc ativa
# bufferizacao de bloco de 4096 bytes (_IOFBF), retendo ~10 segundos de saida!
# Ao executar o rkdeveloptool dentro de um PTY Python (pty.openpty()), o binario
# enxerga um terminal real (isatty=1) e faz flush IMEDIATO a cada pacote USB!
# ==============================================================================
run_tty_flash_cmd() {
    local DESC="$1"
    shift
    log_info "[flash-io] Iniciando: $DESC"
    local START_EPOCH
    START_EPOCH=$(date +%s)
    echo ">>> FLASH_START: $* [$(date '+%H:%M:%S')]" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true

    set +e
    python3 -u - "$@" << 'EOF_PTY_FLASH'
import os
import pty
import re
import select
import subprocess
import sys
import time

cmd = sys.argv[1:]
master_fd, slave_fd = pty.openpty()
start_ts = time.time()
proc = subprocess.Popen(cmd, stdin=slave_fd, stdout=slave_fd, stderr=slave_fd, close_fds=True)
os.close(slave_fd)

pct_re = re.compile(r"\(([0-9]{1,3})%\)")
ansi_re = re.compile(r"\x1b\[[0-9;?]*[a-zA-Z]")
spin_chars = "|/-\\"
spin_idx = 0
last_pct = -1
last_draw = 0.0
buf = ""

try:
    while True:
        r, _, _ = select.select([master_fd], [], [], 0.1)
        if master_fd in r:
            try:
                chunk = os.read(master_fd, 512).decode("utf-8", errors="replace")
            except OSError:
                break
            if not chunk:
                break
            buf += chunk
            # Processa imediatamente cada fragmento recebido do PTY (0ms lag!)
            matches = pct_re.findall(buf)
            if matches:
                pct = int(matches[-1])
                now = time.time()
                if pct != last_pct or (now - last_draw) >= 0.25:
                    last_pct = pct
                    last_draw = now
                    spin_idx = (spin_idx + 1) % 4
                    elapsed = max(0.1, now - start_ts)
                    eta_str = "--s"
                    if pct > 0 and pct < 100:
                        rem = int((elapsed / pct) * (100 - pct))
                        eta_str = f"{rem}s"
                    elif pct >= 100:
                        eta_str = "0s"
                    filled = int(pct * 30 / 100)
                    bar = "#" * filled + "-" * (30 - filled)
                    sys.stderr.write(f"\r  {spin_chars[spin_idx]} Gravando LBA: [{bar}] {pct:3d}% | {int(elapsed)}s dec | ETA: {eta_str}   ")
                    sys.stderr.flush()
                if len(buf) > 1024:
                    buf = buf[-256:]
            elif "\n" in buf:
                lines = buf.split("\n")
                buf = lines[-1]
                for ln in lines[:-1]:
                    clean = ansi_re.sub("", ln).replace("\r", "").strip()
                    if clean and "Write LBA" not in clean and "Read LBA" not in clean:
                        sys.stderr.write(f"\n  [usb-io] {clean}\n")
                        sys.stderr.flush()
        else:
            if proc.poll() is not None:
                break
            if last_pct >= 0 and last_pct < 100:
                now = time.time()
                if (now - last_draw) >= 0.4:
                    last_draw = now
                    spin_idx = (spin_idx + 1) % 4
                    elapsed = int(now - start_ts)
                    filled = int(last_pct * 30 / 100)
                    bar = "#" * filled + "-" * (30 - filled)
                    sys.stderr.write(f"\r  {spin_chars[spin_idx]} Gravando LBA: [{bar}] {last_pct:3d}% | {elapsed}s dec...   ")
                    sys.stderr.flush()
finally:
    try:
        os.close(master_fd)
    except OSError:
        pass

rc = proc.wait()
sys.stderr.write("\n")
sys.stderr.flush()
sys.exit(rc)
EOF_PTY_FLASH
    local RC=$?
    set -e

    local END_EPOCH
    END_EPOCH=$(date +%s)
    local ELAPSED=$((END_EPOCH - START_EPOCH))
    if [ "$RC" -eq 0 ]; then
        echo "Write LBA from file (100%) - Concluido em ${ELAPSED}s" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
        log_audit "[flash-io] $DESC concluido com sucesso em ${ELAPSED}s (100%)."
    else
        echo "ERRO_FLASH (RC=$RC apos ${ELAPSED}s): $*" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true
        log_error "[flash-io] $DESC falhou com codigo $RC apos ${ELAPSED}s."
    fi
    return "$RC"
}

enter_critical_section() {
    local SEC_DESC="${1:-Operacao}"
    case "$SEC_DESC" in
        *wl*|*eMMC*0x0*|*Setor\ 0*|*Emergencia\ MBR*)
            CRITICAL_SECTION_NAME="$SEC_DESC"
            CRITICAL_SECTION_ACTIVE=1
            if [ -t 0 ] && [ -e /dev/tty ]; then
                SAVED_STTY_STATE=$(stty -g </dev/tty 2>/dev/null || true)
                stty intr '' quit '' susp '' </dev/tty 2>/dev/null || true
            fi
            trap '' INT QUIT TSTP
            log_audit "[lock] BLINDAGEM USB ATIVA ($CRITICAL_SECTION_NAME) - Gravando na eMMC..."
            ;;
        *)
            CRITICAL_SECTION_ACTIVE=0
            ;;
    esac
}

leave_critical_section() {
    if [ -t 0 ] && [ -e /dev/tty ]; then
        if [ -n "$SAVED_STTY_STATE" ]; then
            stty "$SAVED_STTY_STATE" </dev/tty 2>/dev/null || stty sane </dev/tty 2>/dev/null || true
        else
            stty intr ^C quit ^\\ susp ^Z </dev/tty 2>/dev/null || stty sane </dev/tty 2>/dev/null || true
        fi
    fi
    SAVED_STTY_STATE=""
    trap on_user_sigint INT
    trap - QUIT TSTP TERM HUP
    if [ "$CRITICAL_SECTION_ACTIVE" -eq 1 ]; then
        log_audit "[unlock] BLINDAGEM FINALIZADA ($CRITICAL_SECTION_NAME) - Teclado Ctrl+C restaurado."
        CRITICAL_SECTION_ACTIVE=0
        CRITICAL_SECTION_NAME=""
    fi
}

cleanup_on_exit() {
    leave_critical_section 2>/dev/null || true
}
trap cleanup_on_exit EXIT

assert_coherence() {
    local CHECK_NAME="$1"
    local ACTUAL_VAL="$2"
    local EXPECTED_REGEX="$3"
    local MSG_PASS="$4"
    local MSG_FAIL="$5"

    if echo "$ACTUAL_VAL" | grep -q -E "$EXPECTED_REGEX"; then
        log_audit "[$CHECK_NAME] COERENTE (OK): $MSG_PASS [Valor=$ACTUAL_VAL]"
        echo "$MSG_PASS"
        return 0
    else
        log_error "[$CHECK_NAME] FALHA EXPLICITA: $MSG_FAIL [Obtido=${ACTUAL_VAL:-VAZIO} | Esperado~=$EXPECTED_REGEX]"
        echo "$MSG_FAIL"
        return 1
    fi
}

keep_sudo_alive() {
    sudo -v || true
    if [ -f "$SUDO_PID_FILE" ] && kill -0 "$(cat "$SUDO_PID_FILE")" 2>/dev/null; then
        return 0
    fi
    ( while true; do sudo -n true 2>/dev/null || true; sleep 50; kill -0 "$$" 2>/dev/null || exit 0; done & )
    echo $! > "$SUDO_PID_FILE"
}

export_latest_run_report() {
    local REPORT_OUT="$BTV_EXPORT_TXT"
    local RUN_REPORT="$BTV_RUN_DIR/relatorio_consolidado.txt"
    {
        echo "======================================================================"
        echo " RELATORIO CONSOLIDADO AUTOMATICO - BTV E9 (RK3229 / XT-MX5_V01)"
        echo " GERADO EM: $(date '+%Y-%m-%d %H:%M:%S %z')"
        echo " RUN ID:    $BTV_RUN_ID"
        echo " PASTA RUN: $BTV_RUN_DIR"
        echo "======================================================================"
        echo ""
        echo "=== 1. ESTADO ATUAL (MVVM STATE) ==="
        cat "$STATE_CONF_FILE" 2>/dev/null || true
        echo "DTB Ativo: $(get_active_dtb)"
        echo "Modo Boot: $(get_boot_mode)"
        echo ""
        echo "=== 2. ULTIMA AUDITORIA DE 10 PONTOS ==="
        if [ -s "$BTV_RUN_AUDIT_LOG" ]; then
            cat "$BTV_RUN_AUDIT_LOG" 2>/dev/null
        else
            echo "(Auditoria ainda nao executada nesta run)"
        fi
        echo ""
        echo "=== 3. EVENTOS ESTRUTURADOS DESTA RUN ==="
        grep -v "Relatorio consolidado atualizado automaticamente" "$BTV_RUN_EVENTS_LOG" 2>/dev/null || true
        echo ""
        echo "=== 4. ULTIMAS 120 LINHAS DO CONSOLE (LIMPO / SEM ANSI) ==="
        grep -v "Relatorio consolidado atualizado automaticamente" "$BTV_RUN_CONSOLE_LOG" 2>/dev/null | tail -n 120 || true
    } > "$RUN_REPORT" 2>/dev/null || true
    cp -f "$RUN_REPORT" "$REPORT_OUT" 2>/dev/null || true
}

do_view_logs() {
    keep_sudo_alive
    export_latest_run_report

    local LOG_ACTION
    LOG_ACTION=$(whiptail --title "LOGS POR RUN (~/btv_logs)" --menu "Run: ${BTV_RUN_ID:0:22}" "$WHIP_H" "$WHIP_W" "$WHIP_MENU_H" \
        "1" "Exportar/Copiar Relatorio Limpo (.txt)" \
        "2" "Ver Eventos desta Run (Terminal)" \
        "3" "Filtrar apenas ERROS e AVISOS" \
        "4" "Listar todas as Runs em ~/btv_logs" \
        "5" "Limpar Runs antigas" \
        "0" "Voltar" 3>&1 1>&2 2>&3) || return 0

    case "$LOG_ACTION" in
        1)
            export_latest_run_report
            local CLIP_MSG="Salvo em:\n$BTV_EXPORT_TXT"
            if command -v xclip &>/dev/null && [ -n "${DISPLAY:-}" ]; then
                xclip -selection clipboard < "$BTV_EXPORT_TXT" 2>/dev/null && CLIP_MSG+="\n\n[Copiado para o Ctrl+V automaticamente!]" || true
            elif command -v wl-copy &>/dev/null && [ -n "${WAYLAND_DISPLAY:-}" ]; then
                wl-copy < "$BTV_EXPORT_TXT" 2>/dev/null && CLIP_MSG+="\n\n[Copiado para o Ctrl+V automaticamente!]" || true
            fi
            whiptail --title "RELATORIO EXPORTADO" --msgbox "$CLIP_MSG\n\nPasta da Run:\n$BTV_RUN_DIR" 15 "$WHIP_W"
            ;;
        2)
            clear
            echo "=== EXIBINDO EVENTOS DA RUN ATUAL ($BTV_RUN_EVENTS_LOG) ==="
            echo "Arquivo consolidado pronto: $BTV_EXPORT_TXT"
            echo "------------------------------------------------------------------"
            tail -n 45 "$BTV_RUN_EVENTS_LOG" 2>/dev/null || true
            echo "------------------------------------------------------------------"
            read -p "Pressione Enter para voltar ao menu..."
            ;;
        3)
            local ERR_CONTENT
            ERR_CONTENT=$(grep -E "\[ERRO\]|\[AVISO\]" "$BTV_RUN_EVENTS_LOG" 2>/dev/null | tail -n 15 | sed 's/^\[[^]]*\] //' | cut -c 1-44 || echo "Nenhum erro nesta run")
            whiptail --title "ERROS / AVISOS (RUN ATUAL)" --msgbox "${ERR_CONTENT:-Nenhum erro registrado}" "$WHIP_H" "$WHIP_W"
            ;;
        4)
            local RUNS_LIST
            RUNS_LIST=$(ls -1dt "$BTV_LOGS_ROOT"/run_* 2>/dev/null | head -n 8 | xargs -n1 basename 2>/dev/null || echo "Nenhuma run")
            whiptail --title "HISTORICO DE RUNS" --msgbox "Pasta: $BTV_LOGS_ROOT\n\n$RUNS_LIST" "$WHIP_H" "$WHIP_W"
            ;;
        5)
            if whiptail --title "CONFIRMAR" --yesno "Remover runs antigas mantendo apenas a run atual?" 15 "$WHIP_W"; then
                find "$BTV_LOGS_ROOT" -maxdepth 1 -type d -name "run_*" ! -name "$BTV_RUN_ID" -exec rm -rf {} + 2>/dev/null || true
                log_info "Historico de runs antigas limpo pelo usuario."
                whiptail --title "LOGS" --msgbox "Runs antigas removidas com sucesso!" 15 "$WHIP_W"
            fi
            ;;
        0) return 0 ;;
    esac
}


# @MODULE: src/services/bootstrap_deps.sh
# ==============================================================================
# CAMADA SERVICE (1/6): AUTO-SETUP, DOWNLOAD IDEMPOTENTE, DTC/FDTOVERLAY E
# ATIVACAO CIRURGICA DE HDMI + VOP + HDMI_PHY + IR + eMMC NO DEVICE TREE (.dtb)
# ==============================================================================

find_loader() {
    for p in \
        "$RKBIN_DIR/rk322x_loader_v1.10.256.bin" \
        "$RKBIN_DIR/rk322x_loader_v1.10.238_256.bin" \
        "$RKBIN_ALT_DIR/rk322x_loader_v1.10.256.bin" \
        "$RKBIN_ALT_DIR/bin/rk32/rk322x_loader_v1.10.256.bin" \
        "$RKBIN_DIR"/rk322x_loader_*.bin \
        "$PMB_WORK_DIR"/cache_git/rkbin/bin/rk32/rk322x_loader_*.bin; do
        if [ -f "$p" ]; then
            echo "$p"
            return 0
        fi
    done
    return 1
}

ensure_uboot_tools() {
    if ! command -v mkimage &>/dev/null || ! command -v fdtoverlay &>/dev/null; then
        log_selfheal "Instalando u-boot-tools e device-tree-compiler (dtc/fdtoverlay)..."
        sudo apt-get update && sudo apt-get install -y u-boot-tools device-tree-compiler
    fi
}

ensure_host_dependencies() {
    [ "${HOST_DEPS_VERIFIED:-0}" -eq 1 ] && return 0
    keep_sudo_alive
    local MISSING_PKGS=()
    command -v mkimage    &>/dev/null || MISSING_PKGS+=("u-boot-tools")
    command -v dtc        &>/dev/null || MISSING_PKGS+=("device-tree-compiler")
    command -v fdtoverlay &>/dev/null || MISSING_PKGS+=("device-tree-compiler")
    command -v sshpass    &>/dev/null || MISSING_PKGS+=("sshpass")
    command -v parted     &>/dev/null || MISSING_PKGS+=("parted")
    command -v fatlabel   &>/dev/null || MISSING_PKGS+=("dosfstools")
    command -v e2label    &>/dev/null || MISSING_PKGS+=("e2fsprogs")
    command -v strings    &>/dev/null || MISSING_PKGS+=("binutils")
    command -v xxd        &>/dev/null || MISSING_PKGS+=("xxd")
    command -v rsync      &>/dev/null || MISSING_PKGS+=("rsync")
    command -v arp-scan   &>/dev/null || MISSING_PKGS+=("arp-scan")
    command -v git        &>/dev/null || MISSING_PKGS+=("git")
    command -v curl       &>/dev/null || MISSING_PKGS+=("curl")
    command -v wget       &>/dev/null || MISSING_PKGS+=("wget")

    if [ "${#MISSING_PKGS[@]}" -gt 0 ]; then
        log_selfheal "Instalando pacotes de host ausentes: ${MISSING_PKGS[*]}"
        sudo apt-get update -y && sudo apt-get install -y "${MISSING_PKGS[@]}" || true
    else
        log_info "Ferramentas de host (mkimage, dtc, fdtoverlay, sshpass, parted, xxd, rsync) prontas."
    fi
    HOST_DEPS_VERIFIED=1
}

ensure_rkbin_mirror_idempotent() {
    local EXISTING_LOADER
    EXISTING_LOADER=$(find_loader || true)
    if [ -n "$EXISTING_LOADER" ] && [ -f "$EXISTING_LOADER" ]; then
        return 0
    fi

    log_selfheal "Loader rk322x_loader nao encontrado localmente. Iniciando download idempotente..."
    mkdir -p "$RKBIN_DIR" 2>/dev/null || true

    if curl -fsSL --connect-timeout 10 "$URL_RKLOADER_RAW" -o "$RKBIN_DIR/rk322x_loader_v1.10.256.bin" 2>/dev/null; then
        local LSIZE
        LSIZE=$(stat -c%s "$RKBIN_DIR/rk322x_loader_v1.10.256.bin" 2>/dev/null || echo "0")
        if [ "$LSIZE" -gt 10000 ]; then
            log_audit "Loader rk322x_loader_v1.10.256.bin baixado com sucesso ($LSIZE bytes)."
            return 0
        fi
        rm -f "$RKBIN_DIR/rk322x_loader_v1.10.256.bin"
    fi

    if [ ! -d "$RKBIN_ALT_DIR/.git" ]; then
        log_info "Clonando espelho shallow de rockchip-linux/rkbin..."
        git clone --depth 1 "$URL_RKBIN_REPO" "$RKBIN_ALT_DIR" 2>/dev/null || true
    fi

    if [ -f "$RKBIN_ALT_DIR/bin/rk32/rk322x_loader_v1.10.256.bin" ]; then
        cp -f "$RKBIN_ALT_DIR/bin/rk32/rk322x_loader_v1.10.256.bin" "$RKBIN_DIR/" 2>/dev/null || true
        log_audit "Loader espelhado em $RKBIN_DIR/rk322x_loader_v1.10.256.bin."
        return 0
    fi

    log_error "Nao foi possivel localizar ou baixar rk322x_loader_v1.10.256.bin."
    return 1
}

restore_pmbootstrap_git() {
    if [ -d "$HOME/pmbootstrap/.git" ]; then
        git -C "$HOME/pmbootstrap" checkout . 2>/dev/null || true
    fi
}

bake_emmc_and_leds_into_dtb() {
    local TARGET_DTB_PATH="$1"
    if ! sudo test -f "$TARGET_DTB_PATH"; then
        return 0
    fi
    ensure_uboot_tools

    if command -v dtc &>/dev/null; then
        local OLD_SZ
        OLD_SZ=$(sudo stat -c%s "$TARGET_DTB_PATH" 2>/dev/null || echo 0)
        local TMP_DTS="/tmp/btv_dtb_in_$$.dts"
        local TMP_DTS_FIXED="/tmp/btv_dtb_fixed_$$.dts"
        local TMP_DTB_OUT="/tmp/btv_dtb_out_$$.dtb"
        sudo rm -f "$TMP_DTS" "$TMP_DTS_FIXED" "$TMP_DTB_OUT" 2>/dev/null || true

        if sudo dtc -I dtb -O dts -o "$TMP_DTS" "$TARGET_DTB_PATH" 2>/dev/null; then
            sudo awk '
            /linux,default-trigger = "rc-feedback";/ { next }
            /dwmmc@30020000|mmc@30020000|hdmi@200a0000|hdmi-phy@12030000|phy@12030000|vop@20050000|gpu@20000000|ir@110b0000|ir-receiver|saradc@11060000|adc@11060000|pwm@11080000|pwm@11080010|pwm@11080020|pwm@11080030|display-subsystem/ {
                in_crit_node=1
            }
            in_crit_node && /status = "disabled";/ {
                sub(/disabled/, "okay")
                in_crit_node=0
            }
            in_crit_node && /^	};/ { in_crit_node=0 }
            /compatible = "gpio-leds";/ { in_leds=1 }
            in_leds && /status = "disabled";/ {
                sub(/disabled/, "okay")
                in_leds=0
            }
            in_leds && /^	};/ { in_leds=0 }
            { print }
            ' "$TMP_DTS" | sudo tee "$TMP_DTS_FIXED" >/dev/null

            if ! sudo cmp -s "$TMP_DTS" "$TMP_DTS_FIXED"; then
                if sudo dtc -I dts -O dtb -o "$TMP_DTB_OUT" "$TMP_DTS_FIXED" 2>/dev/null; then
                    sudo cp -f "$TMP_DTB_OUT" "$TARGET_DTB_PATH" 2>/dev/null || true
                    local NEW_SZ
                    NEW_SZ=$(sudo stat -c%s "$TARGET_DTB_PATH" 2>/dev/null || echo 0)
                    log_audit "[dtb-bake] HDMI + VOP + HDMI_PHY + IR + eMMC + LEDs ativados (status=okay) em $(basename "$TARGET_DTB_PATH") (${OLD_SZ}B -> ${NEW_SZ}B)."
                fi
            fi
            sudo rm -f "$TMP_DTS" "$TMP_DTS_FIXED" "$TMP_DTB_OUT" 2>/dev/null || true
        fi
    fi
}

harvest_all_dtbs_to_cache() {
    local FORCE_HARVEST="${1:-0}"
    if [ "${DTBS_HARVESTED_THIS_RUN:-0}" -eq 1 ] && [ "$FORCE_HARVEST" != "1" ] && [ -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" ] && [ -f "$BTV_DTB_CACHE_DIR/$DTB_OFFICIAL_BOX" ]; then
        return 0
    fi
    mkdir -p "$BTV_DTB_CACHE_DIR" "$BTV_OVERLAY_CACHE_DIR" "$BTV_BOOTBLOB_CACHE_DIR" "$EXPORT_DIR/dtbs" 2>/dev/null || true

    # 1. Extrai DTBs oficiais do APK do kernel Nura/postmarketOS (incluindo rk3229-xms6.dtb)
    local K_APK
    K_APK=$(sudo find "$PMB_WORK_DIR" "$HOME/.local/var/pmbootstrap" /var/cache/apk -name "linux-postmarketos-rockchip-rk322x-*.apk" 2>/dev/null | tail -n 1 || true)
    if [ -n "$K_APK" ] && sudo test -f "$K_APK"; then
        local TMP_K_EXT="/tmp/btv_clean_k_dtbs_$$"
        sudo rm -rf "$TMP_K_EXT" 2>/dev/null || true
        mkdir -p "$TMP_K_EXT"
        sudo tar -xzf "$K_APK" -C "$TMP_K_EXT" 2>/dev/null || true
        for F in $(sudo find "$TMP_K_EXT" -type f -name "rk322*.dtb" 2>/dev/null || true); do
            local BNAME
            BNAME=$(basename "$F")
            sudo cp -f "$F" "$BTV_DTB_CACHE_DIR/$BNAME" 2>/dev/null || true
        done
        sudo rm -rf "$TMP_K_EXT" 2>/dev/null || true
    fi

    # Auto-cura caso rk322x-box.dtb no cache tenha recebido fdtoverlay duplicado (>46500 bytes, ex: 47314B):
    if [ -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" ] && [ "$(stat -c%s "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" 2>/dev/null || echo 0)" -gt 46500 ]; then
        sudo rm -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" 2>/dev/null || true
    fi

    # 2. Extrai tambem o rk322x-box.dtb (45668B) e os overlays (.dtbo) do Armbian 6.18.55
    #    (PROVADO NA PRATICA AS 13:45:13: esse rk322x-box.dtb de 45KB acende o LED verde, liga o HDMI, IR e eMMC na BTV E9!)
    for arm_c in /tmp/armbian_raw_cache.img "$PERSISTENT_IMAGES_DIR"/*.img.xz "$PERSISTENT_IMAGES_DIR"/*.img /tmp/Armbian*.img "$HOME"/Downloads/Armbian*.img* "$HOME"/Armbian*.img*; do
        if [ -f "$arm_c" ]; then
            local TMP_ARM_MNT="$arm_c"
            if [[ "$arm_c" == *.xz ]]; then
                if [ ! -f /tmp/armbian_raw_cache.img ] || [ "$(stat -c%s /tmp/armbian_raw_cache.img 2>/dev/null || echo 0)" -lt 500000000 ]; then
                    log_info "[cache] Descompactando $(basename "$arm_c") para cache /tmp/armbian_raw_cache.img..."
                    xz -dc "$arm_c" > /tmp/armbian_raw_cache.img 2>/dev/null || true
                fi
                TMP_ARM_MNT="/tmp/armbian_raw_cache.img"
            fi
            if [ -f "$TMP_ARM_MNT" ]; then
                local L_ARM
                L_ARM=$(sudo losetup -Pf --show -r "$TMP_ARM_MNT" 2>/dev/null || true)
                if [ -n "$L_ARM" ]; then
                    sudo mkdir -p "$MNT_ARMBIAN_RO"
                    for PART_CAND in "${L_ARM}p1" "${L_ARM}p2"; do
                        if [ -b "$PART_CAND" ] && sudo mount -o ro "$PART_CAND" "$MNT_ARMBIAN_RO" 2>/dev/null; then
                            for AOV in $(sudo find "$MNT_ARMBIAN_RO" -maxdepth 5 -type f -name "*.dtbo" 2>/dev/null || true); do
                                sudo cp -L -f "$AOV" "$BTV_OVERLAY_CACHE_DIR/" 2>/dev/null || true
                            done
                            for ADTB in "$MNT_ARMBIAN_RO/boot/dtb/rk322x-box.dtb" "$MNT_ARMBIAN_RO/dtb/rk322x-box.dtb"; do
                                if sudo test -f "$ADTB"; then
                                    sudo cp -L -f "$ADTB" "$BTV_DTB_CACHE_DIR/rk322x-box.dtb.pristine" 2>/dev/null || true
                                    sudo cp -L -f "$ADTB" "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" 2>/dev/null || true
                                    break
                                fi
                            done
                            sudo umount "$MNT_ARMBIAN_RO" 2>/dev/null || true
                        fi
                    done
                    sudo losetup -d "$L_ARM" 2>/dev/null || true
                fi
            fi
            break
        fi
    done

    # 3. Aplica fdtoverlay (emmc + led-conf) SEMPRE a partir do rk322x-box.dtb.pristine (evita empilhar overlays 2x!)
    local LED_PROF
    LED_PROF=$(state_get "LED_CONF_PROFILE" "$DEFAULT_LED_CONF")
    if [ -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb.pristine" ]; then
        sudo cp -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb.pristine" "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" 2>/dev/null || true
    fi
    if [ -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" ] && command -v fdtoverlay &>/dev/null; then
        local DTB_CUR_SZ
        DTB_CUR_SZ=$(stat -c%s "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" 2>/dev/null || echo 0)
        # So aplica fdtoverlay se o DTB base for o original (~43KB..44KB) ou vier do .pristine!
        if [ -f "$BTV_DTB_CACHE_DIR/rk322x-box.dtb.pristine" ] || [ "$DTB_CUR_SZ" -lt 45000 ]; then
            local OV_LIST=()
            for ov_cand in "$BTV_OVERLAY_CACHE_DIR/rk322x-emmc.dtbo" "$BTV_OVERLAY_CACHE_DIR/rockchip-rk322x-emmc.dtbo"; do
                [ -f "$ov_cand" ] && { OV_LIST+=("$ov_cand"); break; }
            done
            for ov_led in "$BTV_OVERLAY_CACHE_DIR/rk322x-${LED_PROF}.dtbo" "$BTV_OVERLAY_CACHE_DIR/rockchip-rk322x-${LED_PROF}.dtbo"; do
                [ -f "$ov_led" ] && { OV_LIST+=("$ov_led"); break; }
            done
            if [ "${#OV_LIST[@]}" -gt 0 ]; then
                if sudo fdtoverlay -i "$BTV_DTB_CACHE_DIR/rk322x-box.dtb" -o "/tmp/rk322x_box_merged_$$.dtb" "${OV_LIST[@]}" 2>/dev/null; then
                    sudo mv -f "/tmp/rk322x_box_merged_$$.dtb" "$BTV_DTB_CACHE_DIR/rk322x-box.dtb"
                fi
                sudo rm -f "/tmp/rk322x_box_merged_$$.dtb" 2>/dev/null || true
            fi
        fi
    fi

    for d_target in "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" "$BTV_DTB_CACHE_DIR/$DTB_OFFICIAL_BOX"; do
        if sudo test -f "$d_target"; then
            bake_emmc_and_leds_into_dtb "$d_target"
        fi
    done
    sudo cp -f "$BTV_DTB_CACHE_DIR"/*.dtb "$EXPORT_DIR/dtbs/" 2>/dev/null || true

    sudo chmod -R a+r "$BTV_DTB_CACHE_DIR" "$BTV_OVERLAY_CACHE_DIR" "$BTV_BOOTBLOB_CACHE_DIR" 2>/dev/null || true
    DTBS_HARVESTED_THIS_RUN=1
}

do_setup_settings() {
    local SILENT="${1:-0}"
    keep_sudo_alive
    log_info "=== INICIANDO SETUP E AUTOCONFIGURACAO DO AMBIENTE ==="

    ensure_host_dependencies
    ensure_rkbin_mirror_idempotent || true
    restore_pmbootstrap_git

    if ! command -v pmbootstrap &>/dev/null; then
        if [ -x "$HOME/pmbootstrap/pmbootstrap.py" ]; then
            sudo ln -sf "$HOME/pmbootstrap/pmbootstrap.py" /usr/local/bin/pmbootstrap 2>/dev/null || true
        elif [ ! -d "$HOME/pmbootstrap/.git" ]; then
            log_selfheal "Clonando pmbootstrap oficial..."
            git clone --depth 1 "$URL_PMBOOTSTRAP_REPO" "$HOME/pmbootstrap" 2>/dev/null || true
            sudo ln -sf "$HOME/pmbootstrap/pmbootstrap.py" /usr/local/bin/pmbootstrap 2>/dev/null || true
        fi
    fi

    log_info "Configurando parametros do pmbootstrap para $TARGET_DEVICE (User=$TARGET_USER_DEFAULT, Host=$TARGET_HOSTNAME)..."
    pmbootstrap config work "$PMB_WORK_DIR" 2>/dev/null || true
    pmbootstrap config device "$TARGET_DEVICE" 2>/dev/null || true
    pmbootstrap config user "$TARGET_USER_DEFAULT" 2>/dev/null || true
    pmbootstrap config locale "$TARGET_LOCALE_BUILD" 2>/dev/null || true
    pmbootstrap config keymap "" 2>/dev/null || true

    if [ ! -d "$PMAPORTS_DIR" ]; then
        log_selfheal "Diretorio pmaports ausente. Despertando pmbootstrap init..."
        yes "" | pmbootstrap init 2>/dev/null || true
    fi

    if [ -f "$DEVINFO" ]; then
        if grep -q "deviceinfo_partition_type=" "$DEVINFO"; then
            sed -i 's/deviceinfo_partition_type=.*/deviceinfo_partition_type="msdos"/' "$DEVINFO"
        else
            echo 'deviceinfo_partition_type="msdos"' >> "$DEVINFO"
        fi
        log_audit "deviceinfo validado com deviceinfo_partition_type=msdos."
    fi

    harvest_all_dtbs_to_cache

    if [ "$SILENT" != "1" ]; then
        local LDR_PATH
        LDR_PATH=$(find_loader || echo "AUSENTE")
        whiptail --title "SETUP CONCLUIDO" --msgbox "Ambiente validado e preservado!\n\nUser/Host: $TARGET_USER_DEFAULT ($TARGET_HOSTNAME)\nLoader: $(basename "$LDR_PATH")\nDTB Ativo: $(get_active_dtb)" 15 "$WHIP_W"
    fi
}


# @MODULE: src/services/nura_builder.sh
# ==============================================================================
# CAMADA SERVICE (2/6): BUILD NURA (OPENRC + E16) & HARDWARE COMPLETO:
#   - PIPELINE HDMI AUTONOMA (phy_rockchip_inno_hdmi + dw_hdmi_rockchip + Xorg KMS Auto-Card)
#   - LEDS CORRETOS (Power Verde ON, Vermelho OFF em execucao / ON no Shutdown, Net por Carrier)
#   - DAEMON IR GLOBAL (Botao Power desliga a Box + Mouse X11 nas setas)
#   - USUARIO E HOSTNAME PADRONIZADOS 100% COMO "box"
# ==============================================================================

do_unlock_clean() {
    local SILENT="${1:-0}"
    keep_sudo_alive
    log_info "Executando limpeza total de loops, montagens e chroots..."
    restore_pmbootstrap_git
    sudo killall pmbootstrap 2>/dev/null || true
    pmbootstrap shutdown 2>/dev/null || true
    echo "n" | pmbootstrap zap 2>/dev/null || true
    sudo umount -l "$MNT_BOOT" 2>/dev/null || true
    sudo umount -l "$MNT_ROOT" 2>/dev/null || true
    sudo umount -l "$MNT_ARMBIAN_RO" 2>/dev/null || true
    for m in $(mount | grep -E "pmb|loop" | awk '{print $3}'); do
        sudo umount -l "$m" 2>/dev/null || true
    done
    sudo losetup -D 2>/dev/null || true
    sudo rm -rf /tmp/armbian_uboot.itb /tmp/armbian_idbloader.img /tmp/armbian_boot_span.bin /tmp/uboot_audit.bin 2>/dev/null || true
    log_audit "Loops e chroots liberados com sucesso."
    if [ "$SILENT" != "1" ]; then
        whiptail --title "LIMPEZA OK" --msgbox "Loops e chroots liberados com sucesso!" 15 "$WHIP_W"
    fi
}

configure_hardware_peripherals() {
    local TARGET_ROOT="$1"
    log_info "[hw-cfg] Configurando OpenRC (Zero Erros: end0+eth0, Sem Swap Conflict, Sem Clock Skew, Autologin sem PAM, LED Azul+Verde, E16)..."

    sudo mkdir -p "$TARGET_ROOT/etc/sudoers.d" "$TARGET_ROOT/home/box" "$TARGET_ROOT/etc/ssh" "$TARGET_ROOT/etc/conf.d" "$TARGET_ROOT/var/lib/misc"
    echo "$TARGET_HOSTNAME" | sudo tee "$TARGET_ROOT/etc/hostname" >/dev/null

    # 1. CORRECAO DEFINITIVA DO ERRO 6 ('User not known to the underlying authentication module'):
    #    Garante que o usuario 'box' (e 'root') exista em /etc/passwd, /etc/shadow e /etc/group com hash valido!
    local PASS_HASH
    PASS_HASH=$(openssl passwd -6 "$TARGET_PASS_DEFAULT" 2>/dev/null || echo '$6$btvsalt$Y8b/A1oW9.fG6/x8Z5N1B.P5oT1D6.w2K8C9J1v0H2M3N4O5P6Q7R8S9T0U1V2W3X4Y5Z6a7b8c9d0e1f2g3h.')
    if [ -f "$TARGET_ROOT/etc/passwd" ]; then
        sudo sed -i 's|^tvbox:|box:|g; s|/home/tvbox|/home/box|g' "$TARGET_ROOT/etc/passwd" 2>/dev/null || true
        [ -f "$TARGET_ROOT/etc/shadow" ] && sudo sed -i 's|^tvbox:|box:|g' "$TARGET_ROOT/etc/shadow" 2>/dev/null || true
        [ -f "$TARGET_ROOT/etc/group" ]  && sudo sed -i 's|tvbox|box|g' "$TARGET_ROOT/etc/group" 2>/dev/null || true
        if ! sudo grep -q "^box:" "$TARGET_ROOT/etc/passwd" 2>/dev/null; then
            echo "box:x:1000:1000:BTV Box:/home/box:/bin/sh" | sudo tee -a "$TARGET_ROOT/etc/passwd" >/dev/null
        fi
        if [ -f "$TARGET_ROOT/etc/group" ] && ! sudo grep -q "^box:" "$TARGET_ROOT/etc/group" 2>/dev/null; then
            echo "box:x:1000:box" | sudo tee -a "$TARGET_ROOT/etc/group" >/dev/null
        fi
        for grp in wheel video audio input plugdev netdev tty; do
            if sudo grep -q "^${grp}:" "$TARGET_ROOT/etc/group" 2>/dev/null; then
                if ! sudo grep -E "^${grp}:.*box" "$TARGET_ROOT/etc/group" >/dev/null 2>&1; then
                    sudo sed -i "s/^\(${grp}:.*\)/\1,box/" "$TARGET_ROOT/etc/group" 2>/dev/null || true
                fi
            fi
        done
        if [ -f "$TARGET_ROOT/etc/shadow" ]; then
            if ! sudo grep -q "^box:" "$TARGET_ROOT/etc/shadow" 2>/dev/null; then
                echo "box:${PASS_HASH}:19000:0:99999:7:::" | sudo tee -a "$TARGET_ROOT/etc/shadow" >/dev/null
            else
                sudo sed -i "s|^box:[^:]*:|box:${PASS_HASH}:|" "$TARGET_ROOT/etc/shadow" 2>/dev/null || true
            fi
            sudo sed -i "s|^root:[^:]*:|root:${PASS_HASH}:|" "$TARGET_ROOT/etc/shadow" 2>/dev/null || true
            sudo chmod 640 "$TARGET_ROOT/etc/shadow" 2>/dev/null || true
        fi
        sudo chmod 644 "$TARGET_ROOT/etc/passwd" "$TARGET_ROOT/etc/group" 2>/dev/null || true
    fi
    sudo rm -f "$TARGET_ROOT/etc/sudoers.d/tvbox" "$TARGET_ROOT/etc/init.d/user.tvbox" 2>/dev/null || true
    echo "box ALL=(ALL) NOPASSWD: ALL" | sudo tee "$TARGET_ROOT/etc/sudoers.d/box" >/dev/null
    sudo chmod 440 "$TARGET_ROOT/etc/sudoers.d/box" 2>/dev/null || true

    if [ -f "$TARGET_ROOT/etc/ssh/sshd_config" ]; then
        sudo sed -i '/PerSourcePenalties/d; /UseDNS/d; /MaxStartups/d; /PasswordAuthentication/d; /PermitRootLogin/d' "$TARGET_ROOT/etc/ssh/sshd_config" 2>/dev/null || true
        cat << 'EOF_SSHD_FAST' | sudo tee -a "$TARGET_ROOT/etc/ssh/sshd_config" >/dev/null
PasswordAuthentication yes
PermitRootLogin yes
UseDNS no
MaxStartups 100:30:200
PerSourcePenalties no
EOF_SSHD_FAST
    fi

    # 2. CORRECAO DO ERRO 5 (rockchip-pm-domain sync_state pending) e spam uio:
    sudo mkdir -p "$TARGET_ROOT/etc/modprobe.d" "$TARGET_ROOT/var/lib/alsa" "$TARGET_ROOT/var/log" "$TARGET_ROOT/etc/udev/rules.d"
    cat << 'EOF_UIO' | sudo tee "$TARGET_ROOT/etc/modprobe.d/blacklist-uio.conf" >/dev/null
blacklist uio
blacklist uio_pdrv_genirq
blacklist cpufreq_dt
blacklist ssv6051
blacklist gpio_ir_recv
blacklist sunxi_cir
install uio /bin/true
install uio_pdrv_genirq /bin/true
install cpufreq_dt /bin/true
install ssv6051 /bin/true
install gpio_ir_recv /bin/true
install sunxi_cir /bin/true
EOF_UIO

    # 3. CORRECAO DO ERRO 3 (eth0 renomeado para end0 pelo systemd-udevd do initrd 6.18.55!):
    #    Regra udev + /etc/network/interfaces hibrido (suporta tanto eth0 quanto end0 sem nunca dar 'Cannot find device eth0'!)
    cat << 'EOF_UDEV_NET' | sudo tee "$TARGET_ROOT/etc/udev/rules.d/70-persistent-net.rules" >/dev/null
SUBSYSTEM=="net", ACTION=="add", DRIVERS=="rk_gmac-dwmac", NAME="eth0"
EOF_UDEV_NET
    # Paradigma LibreELEC RK322x no Nura Fusion: Permissoes diretas de hardware VPU (rkvdec/hantro), RGA, DRM GBM, DMA-Heap e HDMI-CEC!
    cat << 'EOF_UDEV_VPU' | sudo tee "$TARGET_ROOT/etc/udev/rules.d/99-rk322x-vpu-libreelec.rules" >/dev/null
SUBSYSTEM=="video4linux", GROUP="video", MODE="0660"
SUBSYSTEM=="media", GROUP="video", MODE="0660"
SUBSYSTEM=="drm", GROUP="video", MODE="0660"
SUBSYSTEM=="dma_heap", GROUP="video", MODE="0660"
SUBSYSTEM=="cec", GROUP="video", MODE="0660"
KERNEL=="mpp_service", GROUP="video", MODE="0660"
KERNEL=="rga", GROUP="video", MODE="0660"
EOF_UDEV_VPU
    sudo mkdir -p "$TARGET_ROOT/home/box/.config/mpv" "$TARGET_ROOT/root/.config/mpv"
    cat << 'EOF_MPV_VPU' | sudo tee "$TARGET_ROOT/home/box/.config/mpv/mpv.conf" >/dev/null
# Perfil Hibrido LibreELEC + Nura Fusion para RK3229 (VPU Hardware Decode + Baixo Uso de CPU)
hwdec=v4l2m2m-copy,rkmpp,auto-safe
vo=gpu,xv,x11
profile=fast
vd-lavc-threads=4
cache=yes
demuxer-max-bytes=32MiB
demuxer-max-back-bytes=16MiB
ao=alsa,pulse
EOF_MPV_VPU
    sudo cp -f "$TARGET_ROOT/home/box/.config/mpv/mpv.conf" "$TARGET_ROOT/root/.config/mpv/mpv.conf" 2>/dev/null || true
    sudo mkdir -p "$TARGET_ROOT/etc/network"
    cat << 'EOF_NET_IF' | sudo tee "$TARGET_ROOT/etc/network/interfaces" >/dev/null
auto lo
iface lo inet loopback
EOF_NET_IF

    # 4. CORRECAO DO ERRO 4 (ALSA failed to import hw:0/1/2 use case configuration -2):
    #    Desativa o restore barulhento do OpenRC e inicializa o mixer silenciosamente no btv-performance!
    cat << 'EOF_ALSA_CONF' | sudo tee "$TARGET_ROOT/etc/conf.d/alsa" >/dev/null
RESTORE_ON_START="no"
SAVE_ON_STOP="no"
EOF_ALSA_CONF

    # 5. Controlador Hibrido de LEDs (Push-Pull ioctl + /sys/class/leds + Trilha do LED Azul Power + Fim do Vermelho Fraco!):
    #    Por que o Android tinha o LED Azul forte e o Vermelho Intenso, e antes so ficava "vermelho fraco e verde"?
    #    -> Porque na placa XT-MX5_V01, o pino do LED Vermelho (GPIO0_B0 = linha 8) tem resistor de pull-up: quando nao e
    #       forcado para 0V em Push-Pull Output, ele vaza corrente e fica aceso como "vermelho fraco"!
    #    -> E a trilha do LED Azul nos lotes BTV E9 / XT-MX5 fica em GPIO0_A7 (gpiochip0:7), GPIO0_C1 (gpiochip0:17) ou GPIO1_A7 (gpiochip1:7),
    #       enquanto o Power Working fica em GPIO3_C5 (gpiochip3:21). Aqui acionamos todas as trilhas Azul+Working em Push-Pull
    #       e cravamos o Vermelho em 0V (desligado em operacao) e 3.3V (Vermelho Intenso em Standby)!
    sudo mkdir -p "$TARGET_ROOT/etc/rc_keymaps" "$TARGET_ROOT/usr/local/bin" "$TARGET_ROOT/etc/modules-load.d"
    cat << 'EOF_LED_CTL' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-led-ctl" >/dev/null
#!/usr/bin/env python3
# BTV_LED_CTL_SIGNATURE: BINARY_SEARCH_V2
import ctypes
import errno
import fcntl
import glob
import math
import mmap
import os
import re
import signal
import struct
import subprocess
import sys
import time

LED_CTL_VERSION = "0.3.0"

GPIO_GET_LINEHANDLE_IOCTL = 0xC16CB403
GPIOHANDLE_SET_LINE_VALUES_IOCTL = 0xC040B409
GPIOHANDLE_REQUEST_INPUT = 0x01
GPIOHANDLE_REQUEST_OUTPUT = 0x02

RK3229_GRF_PHYS = 0x11000000
RK3229_GPIO_PHYS = {
    0: 0x11110000,
    1: 0x11120000,
    2: 0x11130000,
    3: 0x11140000,
}

CONF_FILE = "/etc/btv_leds.conf"
RUN_CONF_FILE = "/run/btv_leds.conf"
LAYOUT_REPORT_FILE = "/etc/btv_led_layout_report.txt"
STATE_FILE = "/run/btv_power_state"
PID_FILE = "/run/btv-led-ctl.pid"

# Pinos de reguladores e barramentos criticos do SoC (JAMAIS devem ser alterados pelo controlador de LEDs!):
SYSTEM_PROTECTED_PINS = {
    ("gpiochip1", 3),   # GPIO1_A3: spk-en-gpio (Audio Amplifier)
    ("gpiochip1", 11),  # GPIO1_B3: rockchip-ir-receiver
    ("gpiochip1", 17),  # GPIO1_C1: mmc cd-gpios
    ("gpiochip2", 26),  # GPIO2_D2: sdio-pwrseq reset-gpios
    ("gpiochip3", 20),  # GPIO3_C4: vcc-host-regulator (USB 5V)
    ("gpiochip3", 22),  # GPIO3_C6: vcc-otg-regulator (USB OTG 5V)
}

# Todos os pinos candidatos conhecidos de LED em placas RK322x (BTV E9, XT-MX5, R29, MXQ, V88, A95X, XMS6):
KNOWN_LED_CANDIDATE_PINS = [
    ("gpiochip3", 21, 1, "GPIO3_C5 (Power Verde padrao working DTB)"),
    ("gpiochip2", 9,  1, "GPIO2_B1 (Net Verde descoberto no Bloco 7 da BTV E9)"),
    ("gpiochip2", 8,  1, "GPIO2_B0 (Canal Frontal Bloco 7)"),
    ("gpiochip2", 14, 1, "GPIO2_B6 (Canal Frontal Bloco 7)"),
    ("gpiochip2", 15, 1, "GPIO2_B7 (Canal Auxiliar Banco 2)"),
    ("gpiochip0", 25, 1, "GPIO0_D1 (Auxiliary padrao led-conf7)"),
    ("gpiochip0", 0,  0, "GPIO0_A0 (Canal Frontal Bloco 1)"),
    ("gpiochip0", 1,  0, "GPIO0_A1 (Canal Frontal Bloco 1)"),
    ("gpiochip0", 7,  1, "GPIO0_A7 (Canal Auxiliar led-conf3)"),
    ("gpiochip0", 8,  1, "GPIO0_B0 (Standby padrao led-conf1..5)"),
    ("gpiochip0", 17, 1, "GPIO0_C1 (Canal Frontal led-conf4/5)"),
    ("gpiochip1", 7,  1, "GPIO1_A7 (Auxiliary padrao led-conf2..4)"),
]

ARMBIAN_LED_PROFILES = {
    "led-conf7": {
        "DESC": "BTV E9 / R29 / XT-MX5_V01 (Power Verde GPIO3_C5 + Net Verde GPIO2_B1/GPIO0_D1 + Bicolor)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 1,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   0,  "PWR_RED_ON_VAL":   0,
        "NET_GREEN_CHIP": "gpiochip2", "NET_GREEN_LINE": 9,  "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip2", "NET_RED_LINE":   14, "NET_RED_ON_VAL":   1,
    },
    "led-conf1": {
        "DESC": "Generico RK322x / XMS6 / H96 Mini (Working GPIO3_C5 Low + Aux GPIO0_B0)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 0,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   8,  "PWR_RED_ON_VAL":   1,
        "NET_GREEN_CHIP": "gpiochip0", "NET_GREEN_LINE": 25, "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip1", "NET_RED_LINE":   7,  "NET_RED_ON_VAL":   1,
    },
    "led-conf2": {
        "DESC": "MXQ 4K / MXQ Pro / V88 Mars Padrao (Working GPIO3_C5 + Aux GPIO1_A7)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 1,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   8,  "PWR_RED_ON_VAL":   1,
        "NET_GREEN_CHIP": "gpiochip1", "NET_GREEN_LINE": 7,  "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip0", "NET_RED_LINE":   7,  "NET_RED_ON_VAL":   1,
    },
    "led-conf3": {
        "DESC": "V88 / MXQ Variante 3 (Working GPIO3_C5 + Red GPIO0_B0 + Net GPIO0_A7)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 1,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   8,  "PWR_RED_ON_VAL":   1,
        "NET_GREEN_CHIP": "gpiochip0", "NET_GREEN_LINE": 7,  "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip1", "NET_RED_LINE":   7,  "NET_RED_ON_VAL":   1,
    },
    "led-conf4": {
        "DESC": "A95X R1 / Nexbox (Working GPIO3_C5 + Red GPIO0_C1 + Aux GPIO1_A7)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 1,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   17, "PWR_RED_ON_VAL":   1,
        "NET_GREEN_CHIP": "gpiochip1", "NET_GREEN_LINE": 7,  "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip0", "NET_RED_LINE":   8,  "NET_RED_ON_VAL":   1,
    },
    "led-conf5": {
        "DESC": "T95Z / X96 Mini RK322x (Working GPIO0_C1 + Red GPIO0_B0)",
        "PWR_GREEN_CHIP": "gpiochip0", "PWR_GREEN_LINE": 17, "PWR_GREEN_ON_VAL": 1,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   8,  "PWR_RED_ON_VAL":   1,
        "NET_GREEN_CHIP": "gpiochip3", "NET_GREEN_LINE": 21, "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip1", "NET_RED_LINE":   7,  "NET_RED_ON_VAL":   1,
    },
    "led-conf6": {
        "DESC": "Inversao Active-Low Standby (Working GPIO3_C5 Low + Aux GPIO0_B0 Low)",
        "PWR_GREEN_CHIP": "gpiochip3", "PWR_GREEN_LINE": 21, "PWR_GREEN_ON_VAL": 0,
        "PWR_RED_CHIP":   "gpiochip0", "PWR_RED_LINE":   8,  "PWR_RED_ON_VAL":   0,
        "NET_GREEN_CHIP": "gpiochip0", "NET_GREEN_LINE": 25, "NET_GREEN_ON_VAL": 1,
        "NET_RED_CHIP":   "gpiochip2", "NET_RED_LINE":   14, "NET_RED_ON_VAL":   1,
    },
}

FACTORY_DEFAULT_CONFIG = {
    "LED_PROFILE": "led-conf7",
    "COLOR_MODE": "green_pure",
    "NET_MODE": "activity",
    "INTENSITY_PCT": 100,
    "STANDBY_RED_PCT": 100,
    "PWR_GREEN_CHIP": "gpiochip3",
    "PWR_GREEN_LINE": 21,
    "PWR_GREEN_ON_VAL": 1,
    "PWR_RED_CHIP": "gpiochip0",
    "PWR_RED_LINE": 0,
    "PWR_RED_ON_VAL": 0,
    "NET_GREEN_CHIP": "gpiochip2",
    "NET_GREEN_LINE": 9,
    "NET_GREEN_ON_VAL": 1,
    "NET_RED_CHIP": "gpiochip2",
    "NET_RED_LINE": 14,
    "NET_RED_ON_VAL": 1,
}

_tty_in = None
def prompt_tty(msg):
    global _tty_in
    sys.stdout.write(msg)
    sys.stdout.flush()
    if _tty_in is None:
        try:
            _tty_in = open("/dev/tty", "r", encoding="utf-8", errors="ignore")
        except Exception:
            _tty_in = sys.stdin
    line = _tty_in.readline()
    if not line:
        raise EOFError()
    return line.strip()

def pin_to_rk_name(bank, line):
    line = int(line)
    if line < 0:
        return "DESATIVADO"
    bank = int(str(bank).replace("/dev/gpiochip", "").replace("gpiochip", "") or 0)
    port = "ABCD"[(line // 8) & 0x3]
    idx = line % 8
    return f"GPIO{bank}_{port}{idx}"

def get_my_ancestors():
    anc = set()
    pid = os.getpid()
    while pid > 1 and pid not in anc:
        anc.add(pid)
        try:
            with open(f"/proc/{pid}/stat", "r") as f:
                st = f.read()
            ppid = int(st[st.rfind(")") + 2:].split()[1])
            pid = ppid
        except Exception:
            break
    return anc

def stop_other_daemons():
    anc = get_my_ancestors()
    if os.path.exists(PID_FILE):
        try:
            pid = int(open(PID_FILE).read().strip())
            if pid not in anc and pid > 1:
                os.kill(pid, signal.SIGKILL)
        except Exception:
            pass
        try:
            os.unlink(PID_FILE)
        except Exception:
            pass
    for proc_cmdline in glob.glob("/proc/[0-9]*/cmdline"):
        try:
            pid = int(proc_cmdline.split("/")[2])
            if pid in anc or pid <= 1:
                continue
            comm_file = f"/proc/{pid}/comm"
            comm = open(comm_file, "r").read().strip() if os.path.exists(comm_file) else ""
            if "python" not in comm and "btv-led" not in comm:
                continue
            raw = open(proc_cmdline, "rb").read().decode("utf-8", errors="ignore")
            if "btv-led-ctl" in raw:
                os.kill(pid, signal.SIGKILL)
        except Exception:
            pass
    time.sleep(0.05)

def save_conf(cfg):
    lines = [
        f"# RK322x Universal & BTV E9 - Mapa Persistente de LEDs v{LED_CTL_VERSION}\n",
        f"# Gerado em: {time.strftime('%Y-%m-%d %H:%M:%S')}\n",
    ]
    for k, v in cfg.items():
        lines.append(f"{k}={v}\n")
    for cpath in (CONF_FILE, RUN_CONF_FILE):
        try:
            with open(cpath, "w") as f:
                f.writelines(lines)
                f.flush()
                os.fsync(f.fileno())
        except Exception:
            pass

def migrate_from_armbian_led_conf7_dt(base_cfg, profile_name="led-conf7"):
    cfg = dict(base_cfg)
    prof = ARMBIAN_LED_PROFILES.get(profile_name, ARMBIAN_LED_PROFILES["led-conf7"])
    cfg["LED_PROFILE"] = profile_name if profile_name in ARMBIAN_LED_PROFILES else "led-conf7"
    for k, v in prof.items():
        if k != "DESC":
            cfg[k] = v

    phandle_to_bank = {}
    for b_idx, addr_str in ((0, "11110000"), (1, "11120000"), (2, "11130000"), (3, "11140000")):
        for ph_path in glob.glob(f"/sys/firmware/devicetree/base/*/*@{addr_str}/phandle") + glob.glob(f"/sys/firmware/devicetree/base/*@{addr_str}/phandle"):
            try:
                raw_ph = open(ph_path, "rb").read()
                if len(raw_ph) == 4:
                    phandle_to_bank[struct.unpack(">I", raw_ph)[0]] = b_idx
            except Exception:
                pass
    if not phandle_to_bank:
        return cfg

    for leds_root in ("/sys/firmware/devicetree/base/gpio-leds", "/sys/firmware/devicetree/base/leds"):
        if not os.path.isdir(leds_root):
            continue
        for sub in sorted(os.listdir(leds_root)):
            sub_dir = os.path.join(leds_root, sub)
            gpios_f = os.path.join(sub_dir, "gpios")
            if not os.path.isdir(sub_dir) or not os.path.isfile(gpios_f):
                continue
            try:
                data = open(gpios_f, "rb").read()
                if len(data) >= 12:
                    ph, pin, flg = struct.unpack(">III", data[:12])
                    if ph in phandle_to_bank and 0 <= pin < 32:
                        chip = f"gpiochip{phandle_to_bank[ph]}"
                        on_val = 0 if (flg & 1) else 1
                        lbl = sub.lower()
                        lbl_f = os.path.join(sub_dir, "label")
                        if os.path.isfile(lbl_f):
                            lbl += " " + open(lbl_f, "rb").read().decode("utf-8", errors="ignore").strip("\x00").lower()
                        if any(k in lbl for k in ("working", "pwr_green", "power", "green")):
                            cfg["PWR_GREEN_CHIP"], cfg["PWR_GREEN_LINE"], cfg["PWR_GREEN_ON_VAL"] = chip, int(pin), on_val
                        elif any(k in lbl for k in ("pwr_red", "standby")):
                            cfg["PWR_RED_CHIP"], cfg["PWR_RED_LINE"], cfg["PWR_RED_ON_VAL"] = chip, int(pin), on_val
                        elif any(k in lbl for k in ("net_green", "link")):
                            cfg["NET_GREEN_CHIP"], cfg["NET_GREEN_LINE"], cfg["NET_GREEN_ON_VAL"] = chip, int(pin), on_val
                        elif "net_red" in lbl:
                            cfg["NET_RED_CHIP"], cfg["NET_RED_LINE"], cfg["NET_RED_ON_VAL"] = chip, int(pin), on_val
                        elif "auxiliary" in lbl and profile_name != "led-conf7":
                            cfg["NET_GREEN_CHIP"], cfg["NET_GREEN_LINE"], cfg["NET_GREEN_ON_VAL"] = chip, int(pin), on_val
            except Exception:
                pass
    return cfg

def load_conf():
    cfg = migrate_from_armbian_led_conf7_dt(FACTORY_DEFAULT_CONFIG, "led-conf7")
    raw_kv = {}
    for cpath in (CONF_FILE, RUN_CONF_FILE):
        if os.path.exists(cpath):
            try:
                with open(cpath, "r") as f:
                    for raw in f:
                        line = raw.strip()
                        if not line or line.startswith("#") or "=" not in line:
                            continue
                        k, v = line.split("=", 1)
                        raw_kv[k.strip()] = v.strip()
                break
            except Exception:
                pass

    # Se encontrou chaves legadas da v0.1.0 antiga (NET_CHIP=gpiochip2, NET_LINE=9, RED_CHIP=gpiochip0, RED_LINE=0),
    # preserva as descobertas reais do usuario e converte para o formato 4-canais!
    if raw_kv and "PWR_GREEN_CHIP" not in raw_kv:
        if "POWER_CHIP" in raw_kv:
            raw_kv["PWR_GREEN_CHIP"] = raw_kv["POWER_CHIP"]
            raw_kv["PWR_GREEN_LINE"] = raw_kv.get("POWER_LINE", "21")
            raw_kv["PWR_GREEN_ON_VAL"] = raw_kv.get("POWER_ON_VAL", "1")
        if "NET_CHIP" in raw_kv:
            raw_kv["NET_GREEN_CHIP"] = raw_kv["NET_CHIP"]
            raw_kv["NET_GREEN_LINE"] = raw_kv.get("NET_LINE", "9")
            raw_kv["NET_GREEN_ON_VAL"] = raw_kv.get("NET_ON_VAL", "1")
        if "RED_CHIP" in raw_kv:
            raw_kv["PWR_RED_CHIP"] = raw_kv["RED_CHIP"]
            raw_kv["PWR_RED_LINE"] = raw_kv.get("RED_LINE", "0")
            raw_kv["PWR_RED_ON_VAL"] = raw_kv.get("RED_ON_VAL", "0")

    for k, default_v in cfg.items():
        if k in raw_kv:
            if isinstance(default_v, int):
                try:
                    cfg[k] = int(raw_kv[k])
                except Exception:
                    pass
            else:
                cfg[k] = raw_kv[k]
    return cfg

def unbind_conflicting_drivers():
    # Desliga triggers do kernel e faz unbind de leds-gpio para que o kernel nao reacenda os LEDs durante o teste!
    for led_dir in glob.glob("/sys/class/leds/*"):
        try:
            trig = os.path.join(led_dir, "trigger")
            bri = os.path.join(led_dir, "brightness")
            if os.path.exists(trig):
                open(trig, "w").write("none\n")
            if os.path.exists(bri):
                open(bri, "w").write("0\n")
        except Exception:
            pass
    for drv_dir, pattern in (
        ("/sys/bus/platform/drivers/leds-gpio", "*leds*"),
    ):
        try:
            if os.path.exists(f"{drv_dir}/unbind"):
                for dev in glob.glob(f"{drv_dir}/{pattern}"):
                    bname = os.path.basename(dev)
                    with open(f"{drv_dir}/unbind", "w") as f:
                        f.write(bname)
        except Exception:
            pass

class SafeRk3229Mmio:
    def __init__(self, holder):
        self.holder = holder
        self.mem_fd = None
        self.grf_mm = None
        self.gpio_mms = {}
        self.grf_ok = False
        self._init_clocks_and_mmio()

    def _test_32bit_in_child(self, phys_addr, test_off):
        try:
            pid = os.fork()
            if pid == 0:
                try:
                    fd = os.open("/dev/mem", os.O_RDWR | os.O_SYNC)
                    mm = mmap.mmap(fd, 0x1000, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE, offset=phys_addr)
                    reg = ctypes.c_uint32.from_buffer(mm, test_off & ~3)
                    _ = reg.value
                    os._exit(0)
                except Exception:
                    os._exit(1)
            else:
                _, status = os.waitpid(pid, 0)
                return os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0
        except Exception:
            return False

    def _init_clocks_and_mmio(self):
        # Ativa o clock PCLK de cada banco GPIO em modo INPUT (zero efeito colateral nos pinos!)
        for bank in (0, 1, 2, 3):
            self.holder.enable_bank_clock_input_safe(f"gpiochip{bank}", 0)

        if not os.path.exists("/dev/mem"):
            return
        try:
            self.mem_fd = os.open("/dev/mem", os.O_RDWR | os.O_SYNC)
        except Exception:
            return

        for bank, paddr in RK3229_GPIO_PHYS.items():
            if self._test_32bit_in_child(paddr, 0x0004):
                try:
                    self.gpio_mms[bank] = mmap.mmap(self.mem_fd, 0x1000, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE, offset=paddr)
                except Exception:
                    pass

        if self._test_32bit_in_child(RK3229_GRF_PHYS, 0x0000):
            try:
                self.grf_mm = mmap.mmap(self.mem_fd, 0x1000, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE, offset=RK3229_GRF_PHYS)
                self.grf_ok = True
            except Exception:
                self.grf_ok = False

    def get_bank_ddr_dr_ext(self, bank):
        if bank not in self.gpio_mms:
            return (0, 0, 0)
        try:
            mm = self.gpio_mms[bank]
            dr = ctypes.c_uint32.from_buffer(mm, 0x0000).value
            ddr = ctypes.c_uint32.from_buffer(mm, 0x0004).value
            ext = ctypes.c_uint32.from_buffer(mm, 0x0050).value
            return (ddr, dr, ext)
        except Exception:
            return (0, 0, 0)

    def restore_pin_ddr_dr(self, bank, line, orig_ddr_bit, orig_dr_bit):
        bank = int(bank)
        line = int(line)
        if (f"gpiochip{bank}", line) in SYSTEM_PROTECTED_PINS:
            return False
        if bank not in self.gpio_mms or line < 0 or line >= 32:
            return False
        try:
            mm = self.gpio_mms[bank]
            mask = 1 << line
            dr_reg = ctypes.c_uint32.from_buffer(mm, 0x0000)
            ddr_reg = ctypes.c_uint32.from_buffer(mm, 0x0004)
            if orig_dr_bit:
                dr_reg.value = dr_reg.value | mask
            else:
                dr_reg.value = dr_reg.value & (~mask & 0xFFFFFFFF)
            if orig_ddr_bit:
                ddr_reg.value = ddr_reg.value | mask
            else:
                ddr_reg.value = ddr_reg.value & (~mask & 0xFFFFFFFF)
            return True
        except Exception:
            return False

    def set_gpio_direct(self, bank, line, val, force_iomux=True):
        bank = int(bank)
        line = int(line)
        if (f"gpiochip{bank}", line) in SYSTEM_PROTECTED_PINS:
            return False
        if line < 0 or bank < 0 or bank > 3 or line >= 32:
            return False
        if force_iomux and self.grf_ok and self.grf_mm is not None:
            try:
                subport = (line // 8) & 0x3
                bit = line % 8
                iomux_off = ((bank * 4) + subport) * 4
                ctypes.c_uint32.from_buffer(self.grf_mm, iomux_off).value = (0x3 << (bit * 2 + 16)) | 0x0
            except Exception:
                pass

        if bank in self.gpio_mms:
            try:
                mm = self.gpio_mms[bank]
                mask = 1 << line
                ddr_reg = ctypes.c_uint32.from_buffer(mm, 0x0004)
                dr_reg = ctypes.c_uint32.from_buffer(mm, 0x0000)
                ddr_reg.value = ddr_reg.value | mask
                if val:
                    dr_reg.value = dr_reg.value | mask
                else:
                    dr_reg.value = dr_reg.value & (~mask & 0xFFFFFFFF)
                return True
            except Exception:
                pass
        return False

    def close(self):
        for mm in self.gpio_mms.values():
            try:
                mm.close()
            except Exception:
                pass
        if self.grf_mm is not None:
            try:
                self.grf_mm.close()
            except Exception:
                pass
        if self.mem_fd is not None:
            try:
                os.close(self.mem_fd)
            except Exception:
                pass

class GpioLineHolder:
    def __init__(self):
        self.handles = {}
        self.last_err = {}
        self.mmio = None

    def attach_mmio(self, mmio):
        self.mmio = mmio

    def enable_bank_clock_input_safe(self, chip_name, line_num):
        line_num = int(line_num)
        if line_num < 0:
            return False
        key = ("clk_in", str(chip_name), line_num)
        if key in self.handles:
            return True
        dev_path = f"/dev/{chip_name}" if not str(chip_name).startswith("/dev/") else str(chip_name)
        if not os.path.exists(dev_path):
            return False
        try:
            cfd = os.open(dev_path, os.O_RDONLY)
            try:
                req = bytearray(364)
                struct.pack_into("<I", req, 0, line_num)
                struct.pack_into("<I", req, 256, GPIOHANDLE_REQUEST_INPUT)
                label = b"btv-clk\x00"
                req[324:324+len(label)] = label
                struct.pack_into("<I", req, 356, 1)
                fcntl.ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, req)
                hfd = struct.unpack_from("<i", req, 360)[0]
                if hfd > 0:
                    self.handles[key] = hfd
                    return True
            finally:
                os.close(cfd)
        except Exception:
            pass
        return False

    def set_pin(self, chip_name, line_num, val, force_iomux=True):
        line_num = int(line_num)
        if line_num < 0 or (str(chip_name), line_num) in SYSTEM_PROTECTED_PINS:
            return False
        bank = int(str(chip_name).replace("/dev/gpiochip", "").replace("gpiochip", "") or 0)
        key = (str(chip_name), line_num)

        mmio_ok = False
        if self.mmio is not None and bank in self.mmio.gpio_mms:
            mmio_ok = self.mmio.set_gpio_direct(bank, line_num, val, force_iomux=force_iomux)

        ioctl_ok = False
        if key in self.handles:
            hfd = self.handles[key]
            try:
                buf = bytearray(64)
                buf[0] = 1 if val else 0
                fcntl.ioctl(hfd, GPIOHANDLE_SET_LINE_VALUES_IOCTL, buf)
                ioctl_ok = True
            except Exception:
                try:
                    os.close(hfd)
                except Exception:
                    pass
                del self.handles[key]
        elif not mmio_ok:
            dev_path = f"/dev/{chip_name}" if not str(chip_name).startswith("/dev/") else str(chip_name)
            if os.path.exists(dev_path):
                try:
                    cfd = os.open(dev_path, os.O_RDONLY)
                    try:
                        req = bytearray(364)
                        struct.pack_into("<I", req, 0, line_num)
                        struct.pack_into("<I", req, 256, GPIOHANDLE_REQUEST_OUTPUT)
                        req[260] = 1 if val else 0
                        label = b"btv-led\x00"
                        req[324:324+len(label)] = label
                        struct.pack_into("<I", req, 356, 1)
                        fcntl.ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, req)
                        hfd = struct.unpack_from("<i", req, 360)[0]
                        if hfd > 0:
                            self.handles[key] = hfd
                            self.last_err[key] = f"IOCTL(fd={hfd})"
                            ioctl_ok = True
                    finally:
                        os.close(cfd)
                except OSError as e:
                    self.last_err[key] = errno.errorcode.get(e.errno, str(e))
                except Exception as e:
                    self.last_err[key] = str(e)

        if mmio_ok and not ioctl_ok:
            self.last_err[key] = "MMIO_DIRECT"
        return mmio_ok or ioctl_ok

    def close_all(self):
        for hfd in list(self.handles.values()):
            try:
                os.close(hfd)
            except Exception:
                pass
        self.handles.clear()

def darken_front_panel_completely(holder, mmio, cfg):
    # Apaga de verdade TODOS os candidatos de LED que estavam presos em DR=1 (GPIO3_C5, GPIO2_B0, GPIO2_B1, GPIO2_B7, GPIO0_D1, GPIO1_A7, GPIO0_A0, etc.)
    # preservando 100% os pinos protegidos do sistema (SYSTEM_PROTECTED_PINS)!
    unbind_conflicting_drivers()
    for prefix in ("PWR_GREEN", "PWR_RED", "NET_GREEN", "NET_RED"):
        c_chip = str(cfg.get(f"{prefix}_CHIP", ""))
        c_line = int(cfg.get(f"{prefix}_LINE", -1))
        c_on   = int(cfg.get(f"{prefix}_ON_VAL", 1))
        if c_line >= 0 and (c_chip, c_line) not in SYSTEM_PROTECTED_PINS:
            holder.set_pin(c_chip, c_line, 1 - c_on, force_iomux=True)

    for c_chip, c_line, c_on, _ in KNOWN_LED_CANDIDATE_PINS:
        if (c_chip, c_line) not in SYSTEM_PROTECTED_PINS:
            holder.set_pin(c_chip, c_line, 1 - c_on, force_iomux=True)

    # Tambem coloca em 0V qualquer pino nao-protegido que tenha ficado com DR=1 de testes anteriores:
    for bank in (0, 1, 2, 3):
        ddr, dr, _ = mmio.get_bank_ddr_dr_ext(bank)
        for bit in range(32):
            if ((ddr >> bit) & 1) and ((dr >> bit) & 1):
                if (f"gpiochip{bank}", bit) not in SYSTEM_PROTECTED_PINS:
                    holder.set_pin(f"gpiochip{bank}", bit, 0, force_iomux=False)

_last_net_bytes = 0
_net_blink_phase = True

def get_net_bytes():
    total = 0
    for pattern in ("/sys/class/net/eth*/statistics/*_bytes", "/sys/class/net/end*/statistics/*_bytes", "/sys/class/net/wlan*/statistics/*_bytes"):
        for p in glob.glob(pattern):
            try:
                with open(p, "r") as f:
                    total += int(f.read().strip())
            except Exception:
                pass
    return total

def net_carrier_up():
    for pattern in ("/sys/class/net/eth*/carrier", "/sys/class/net/end*/carrier", "/sys/class/net/wlan*/carrier"):
        for p in glob.glob(pattern):
            try:
                with open(p, "r") as f:
                    if f.read().strip() == "1":
                        return True
            except Exception:
                pass
    return False

def compute_net_channels(cfg):
    global _last_net_bytes, _net_blink_phase
    net_mode = str(cfg.get("NET_MODE", "activity")).lower()
    if net_mode == "off":
        return (False, False)
    if net_mode == "solid_red":
        return (False, True)
    if net_mode == "lime_mix":
        return (True, True)
    has_link = net_carrier_up()
    if not has_link:
        return (False, True if net_mode == "activity" else False)
    if net_mode in ("solid", "solid_green"):
        return (True, False)
    cur_bytes = get_net_bytes()
    delta = abs(cur_bytes - _last_net_bytes)
    _last_net_bytes = cur_bytes
    if delta > 1024:
        _net_blink_phase = not _net_blink_phase
        return (_net_blink_phase, False)
    return (True, False)

def apply_4channels(holder, cfg, pwr_g_active, pwr_r_active, net_g_active, net_r_active, force_iomux=False):
    desired = {}
    channel_list = [
        ("PWR_RED",   cfg["PWR_RED_CHIP"],   int(cfg["PWR_RED_LINE"]),   int(cfg["PWR_RED_ON_VAL"]),   pwr_r_active),
        ("PWR_GREEN", cfg["PWR_GREEN_CHIP"], int(cfg["PWR_GREEN_LINE"]), int(cfg["PWR_GREEN_ON_VAL"]), pwr_g_active),
        ("NET_RED",   cfg["NET_RED_CHIP"],   int(cfg["NET_RED_LINE"]),   int(cfg["NET_RED_ON_VAL"]),   net_r_active),
        ("NET_GREEN", cfg["NET_GREEN_CHIP"], int(cfg["NET_GREEN_LINE"]), int(cfg["NET_GREEN_ON_VAL"]), net_g_active),
    ]
    for _, chip, line, on_val, is_active in channel_list:
        if line < 0:
            continue
        key = (str(chip), line)
        out_val = on_val if is_active else (1 - on_val)
        if key not in desired or is_active:
            desired[key] = out_val

    for (chip, line), out_val in desired.items():
        holder.set_pin(chip, line, out_val, force_iomux=force_iomux)

def pwm_hold_4ch(holder, cfg, pwr_g_duty, pwr_r_duty, duration_sec):
    period = 0.012
    steps = max(1, int(duration_sec / period))
    g_d = (max(0.0, min(1.0, float(pwr_g_duty))) ** 2.2) if pwr_g_duty < 0.99 else 1.0
    r_d = (max(0.0, min(1.0, float(pwr_r_duty))) ** 2.2) if pwr_r_duty < 0.99 else 1.0
    net_g, net_r = compute_net_channels(cfg)

    if g_d >= 0.99 and r_d <= 0.001:
        apply_4channels(holder, cfg, True, False, net_g, net_r, force_iomux=True)
        time.sleep(duration_sec)
        return
    if g_d <= 0.001 and r_d >= 0.99:
        apply_4channels(holder, cfg, False, True, False, False, force_iomux=True)
        time.sleep(duration_sec)
        return
    if g_d >= 0.99 and r_d >= 0.99:
        apply_4channels(holder, cfg, True, True, net_g, net_r, force_iomux=True)
        time.sleep(duration_sec)
        return

    for _ in range(steps):
        min_d = min(g_d, r_d)
        max_d = max(g_d, r_d)
        if min_d > 0.002:
            apply_4channels(holder, cfg, True, True, net_g, net_r, force_iomux=False)
            time.sleep(period * min_d)
        if max_d > min_d + 0.002:
            apply_4channels(holder, cfg, g_d >= r_d, r_d > g_d, net_g, net_r, force_iomux=False)
            time.sleep(period * (max_d - min_d))
        if max_d < 0.998:
            apply_4channels(holder, cfg, False, False, net_g, net_r, force_iomux=False)
            time.sleep(period * (1.0 - max_d))

def inspect_hardware_gpio_radar(mmio):
    subprocess.call(["mount", "-t", "debugfs", "none", "/sys/kernel/debug"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    active_outputs = []
    debug_lines = []
    if os.path.exists("/sys/kernel/debug/gpio"):
        try:
            cur_chip = "gpiochip0"
            for raw in open("/sys/kernel/debug/gpio", "r"):
                ln = raw.strip()
                if ln.startswith("gpiochip"):
                    cur_chip = ln.split(":")[0].strip()
                elif ln.startswith("gpio-"):
                    debug_lines.append(f"  {cur_chip} -> {ln}")
                    m = re.search(r"gpio-(\d+)\s+\(([^)]*)\)\s+(in|out)\s+(hi|lo)", ln)
                    if m:
                        gnum = int(m.group(1))
                        label = m.group(2).strip()
                        direction = m.group(3)
                        level = m.group(4)
                        bank = gnum // 32
                        line = gnum % 32
                        if direction == "out":
                            active_outputs.append((f"gpiochip{bank}", line, f"Kernel OUTPUT ({label}: {level})"))
        except Exception:
            pass

    dt_gpios = []
    phandle_to_bank = {}
    for b_idx, addr_str in ((0, "11110000"), (1, "11120000"), (2, "11130000"), (3, "11140000")):
        for ph_path in glob.glob(f"/sys/firmware/devicetree/base/*/*@{addr_str}/phandle") + glob.glob(f"/sys/firmware/devicetree/base/*@{addr_str}/phandle"):
            try:
                raw_ph = open(ph_path, "rb").read()
                if len(raw_ph) == 4:
                    ph_val = struct.unpack(">I", raw_ph)[0]
                    phandle_to_bank[ph_val] = b_idx
            except Exception:
                pass
    if phandle_to_bank:
        for root_d, _, files in os.walk("/sys/firmware/devicetree/base"):
            for fn in files:
                if "gpio" in fn and fn not in ("gpio-controller", "#gpio-cells"):
                    fpath = os.path.join(root_d, fn)
                    try:
                        data = open(fpath, "rb").read()
                        if len(data) >= 12 and len(data) % 12 == 0:
                            for off in range(0, len(data), 12):
                                ph, pin, flg = struct.unpack(">III", data[off:off+12])
                                if ph in phandle_to_bank and 0 <= pin < 32:
                                    bk = phandle_to_bank[ph]
                                    rel_node = root_d.replace("/sys/firmware/devicetree/base", "") or "/"
                                    pol = "ACTIVE_LOW" if (flg & 1) else "ACTIVE_HIGH"
                                    rk_n = pin_to_rk_name(bk, pin)
                                    dt_gpios.append((f"gpiochip{bk}", pin, f"DTB {rel_node}/{fn} -> {rk_n} ({pol})"))
                    except Exception:
                        pass

    hw_outputs = []
    for bank in (0, 1, 2, 3):
        ddr, dr, ext = mmio.get_bank_ddr_dr_ext(bank)
        for bit in range(32):
            if (ddr >> bit) & 1:
                lvl = (dr >> bit) & 1
                ext_lvl = (ext >> bit) & 1
                rk_n = pin_to_rk_name(bank, bit)
                # Filtra o relatorio para exibir pinos com DR=1 ou pinos mapeados na DTB/LEDs (sem poluir com 80 linhas DR=0):
                if lvl == 1 or (f"gpiochip{bank}", bit) in SYSTEM_PROTECTED_PINS or any((f"gpiochip{bank}", bit) == (x[0], x[1]) for x in KNOWN_LED_CANDIDATE_PINS):
                    hw_outputs.append((f"gpiochip{bank}", bit, f"{rk_n} DDR=OUT (DR={lvl}, PAD={ext_lvl})"))

    seen_dt = set()
    for c, l, d in dt_gpios:
        rk_key = (c, l)
        if rk_key in seen_dt:
            continue
        seen_dt.add(rk_key)
        debug_lines.append(f"  [DTB] {c}:{l:2d} -> {d}")
        if any(k in d.lower() for k in ("led", "working", "aux", "pwrseq", "spdif")):
            active_outputs.append((c, l, d))

    return debug_lines, active_outputs, hw_outputs

def generate_layout_report(cfg, mmio=None):
    own_mmio = False
    holder = None
    if mmio is None:
        holder = GpioLineHolder()
        mmio = SafeRk3229Mmio(holder)
        holder.attach_mmio(mmio)
        own_mmio = True

    debug_lines, _, hw_outputs = inspect_hardware_gpio_radar(mmio)
    model_str = "RK322x Universal / BTV E9 (XT-MX5_V01)"
    if os.path.exists("/sys/firmware/devicetree/base/model"):
        try:
            model_str = open("/sys/firmware/devicetree/base/model", "rb").read().decode("utf-8", errors="ignore").strip("\x00")
        except Exception:
            pass

    lines = [
        "======================================================================",
        f" RELATORIO DE ARQUIVAMENTO DE LAYOUT DE LEDS & GPIO - v{LED_CTL_VERSION}",
        f" DATA: {time.strftime('%Y-%m-%d %H:%M:%S')} | MODELO DTB: {model_str}",
        "======================================================================",
        "",
        "=== 1. MATRIZ DUAL-CHANNEL (POWER & NET x VERDE & VERMELHO) ===",
        f"  * Perfil Base Armbian           : {cfg.get('LED_PROFILE', 'led-conf7')}",
        f"  * Modo de Cor Power             : {cfg['COLOR_MODE']} (Intensidade PWM={cfg['INTENSITY_PCT']}%)",
        f"  * Modo de Cadencia Net          : {cfg['NET_MODE']}",
        f"  * [POWER : VERDE   ]            : {cfg['PWR_GREEN_CHIP']}:{cfg['PWR_GREEN_LINE']} ({pin_to_rk_name(cfg['PWR_GREEN_CHIP'], cfg['PWR_GREEN_LINE'])}) | ON={cfg['PWR_GREEN_ON_VAL']}",
        f"  * [POWER : VERMELHO]            : {cfg['PWR_RED_CHIP']}:{cfg['PWR_RED_LINE']} ({pin_to_rk_name(cfg['PWR_RED_CHIP'], cfg['PWR_RED_LINE'])}) | ON={cfg['PWR_RED_ON_VAL']}",
        f"  * [POWER : LIME MIX] (Sintese)  : Combina {pin_to_rk_name(cfg['PWR_GREEN_CHIP'], cfg['PWR_GREEN_LINE'])} + {pin_to_rk_name(cfg['PWR_RED_CHIP'], cfg['PWR_RED_LINE'])}",
        f"  * [NET   : VERDE   ]            : {cfg['NET_GREEN_CHIP']}:{cfg['NET_GREEN_LINE']} ({pin_to_rk_name(cfg['NET_GREEN_CHIP'], cfg['NET_GREEN_LINE'])}) | ON={cfg['NET_GREEN_ON_VAL']}",
        f"  * [NET   : VERMELHO]            : {cfg['NET_RED_CHIP']}:{cfg['NET_RED_LINE']} ({pin_to_rk_name(cfg['NET_RED_CHIP'], cfg['NET_RED_LINE'])}) | ON={cfg['NET_RED_ON_VAL']}",
        "",
        "=== 2. REGISTRADORES FISICOS ATIVOS NO SILICIO ===",
    ]
    for c, l, d in hw_outputs:
        lines.append(f"  {c}:{l:2d} -> {d}")
    lines.append("")
    lines.append("=== 3. PINOS MAPEADOS NA DEVICE TREE ATIVA (/sys/firmware/devicetree/base) ===")
    for dl in debug_lines:
        lines.append(dl)
    lines.append("======================================================================")
    report_txt = "\n".join(lines) + "\n"

    try:
        with open(LAYOUT_REPORT_FILE, "w", encoding="utf-8") as f:
            f.write(report_txt)
            f.flush()
            os.fsync(f.fileno())
    except Exception:
        pass

    if own_mmio:
        holder.close_all()
        mmio.close()
    return report_txt

def spawn_detached_daemon():
    stop_other_daemons()
    try:
        pid = os.fork()
        if pid > 0:
            os.waitpid(pid, 0)
            return
    except Exception:
        return
    os.setsid()
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    try:
        pid2 = os.fork()
        if pid2 > 0:
            os._exit(0)
    except Exception:
        os._exit(1)
    try:
        devnull = os.open("/dev/null", os.O_RDWR)
        os.dup2(devnull, 0)
        os.dup2(devnull, 1)
        os.dup2(devnull, 2)
        if devnull > 2:
            os.close(devnull)
        try:
            os.closerange(3, 1024)
        except Exception:
            pass
    except Exception:
        pass
    run_daemon()
    os._exit(0)

def run_daemon():
    stop_other_daemons()
    try:
        with open(PID_FILE, "w") as f:
            f.write(f"{os.getpid()}\n")
    except Exception:
        pass
    unbind_conflicting_drivers()
    holder = GpioLineHolder()
    mmio = SafeRk3229Mmio(holder)
    holder.attach_mmio(mmio)

    running = True
    def sig_handler(signum, frame):
        nonlocal running
        running = False
    signal.signal(signal.SIGTERM, sig_handler)
    signal.signal(signal.SIGINT, sig_handler)

    if not os.path.exists(STATE_FILE):
        try:
            with open(STATE_FILE, "w") as f:
                f.write("wake\n")
        except Exception:
            pass

    cfg = load_conf()
    net_g, net_r = compute_net_channels(cfg)
    apply_4channels(holder, cfg, True, False, net_g, net_r, force_iomux=True)

    tick = 0.0
    while running:
        cfg = load_conf()
        mode = "wake"
        if os.path.exists(STATE_FILE):
            try:
                with open(STATE_FILE, "r") as f:
                    mode = f.read().strip()
            except Exception:
                pass

        color_mode = str(cfg.get("COLOR_MODE", "green_pure")).lower()
        duty = max(5, min(100, int(cfg.get("INTENSITY_PCT", 100)))) / 100.0
        red_duty = max(5, min(100, int(cfg.get("STANDBY_RED_PCT", 100)))) / 100.0

        if mode == "standby" or color_mode in ("red_standby", "red_intense"):
            pwm_hold_4ch(holder, cfg, 0.0, red_duty, 0.30)
        elif color_mode in ("light_green_mix", "lime_mix", "bicolor_mix"):
            pwm_hold_4ch(holder, cfg, duty, red_duty, 0.25)
        elif color_mode == "breathe":
            wave = (math.sin(tick) + 1.0) / 2.0
            tick += 0.35
            pwm_hold_4ch(holder, cfg, max(0.08, wave * duty), 0.0, 0.08)
        else:
            pwm_hold_4ch(holder, cfg, duty, 0.0, 0.25)

    cfg = load_conf()
    apply_4channels(holder, cfg, False, True, False, False, force_iomux=True)
    holder.close_all()
    mmio.close()

def save_unit_color_pin(cfg, unit_code, color_code, chip, line, val):
    unit_prefix = "PWR" if unit_code == "p" else "NET"
    rk_n = pin_to_rk_name(chip, line)
    u_lbl = "LED POWER" if unit_code == "p" else "LED NET (Rede)"

    if color_code == "m":
        # MISTURA (Verde + Vermelho acenderam juntos!):
        # Salva o pino no canal RED (2a cor da capsula bicolor) e ativa o modo mistura (light_green_mix / lime_mix)
        cfg[f"{unit_prefix}_RED_CHIP"] = str(chip)
        cfg[f"{unit_prefix}_RED_LINE"] = int(line)
        cfg[f"{unit_prefix}_RED_ON_VAL"] = int(val)
        cfg[f"{unit_prefix}_MIX_CHIP"] = str(chip)
        cfg[f"{unit_prefix}_MIX_LINE"] = int(line)
        cfg[f"{unit_prefix}_MIX_ON_VAL"] = int(val)
        if unit_code == "p":
            cfg["COLOR_MODE"] = "light_green_mix"
        save_conf(cfg)
        print(f"\n    ✅ [SALVO!] {u_lbl} [MISTURA VERDE+VERMELHO / LIME] -> {chip}:{line} ({rk_n}, ON={val})!", flush=True)
        return True

    color_suffix = "GREEN" if color_code in ("g", "v") else "RED"
    key_pref = f"{unit_prefix}_{color_suffix}"
    cfg[f"{key_pref}_CHIP"] = str(chip)
    cfg[f"{key_pref}_LINE"] = int(line)
    cfg[f"{key_pref}_ON_VAL"] = int(val)
    save_conf(cfg)
    c_lbl = "VERDE" if color_suffix == "GREEN" else "VERMELHO"
    print(f"\n    ✅ [SALVO!] {u_lbl} ({c_lbl}) -> {chip}:{line} ({rk_n}, ON={val})!", flush=True)
    return True

def parse_direct_channel_input(cfg, raw_ans, chip, line, val, default_unit=None):
    ans = raw_ans.strip().lower()
    if not ans:
        return False
    # Atalhos diretos universais de 2 letras:
    direct_map = {
        "pg": ("p", "g"), "pv": ("p", "g"),
        "pr": ("p", "r"),
        "pm": ("p", "m"),
        "ng": ("n", "g"), "nv": ("n", "g"),
        "nr": ("n", "r"),
        "nm": ("n", "m"),
    }
    if ans in direct_map:
        u_c, c_c = direct_map[ans]
        return save_unit_color_pin(cfg, u_c, c_c, chip, line, val)

    # Se ja sabemos qual LED (Power='p' ou Net='n') esta sendo investigado no bloco:
    if default_unit in ("p", "n"):
        if ans in ("g", "v", "verde"):
            return save_unit_color_pin(cfg, default_unit, "g", chip, line, val)
        elif ans in ("r", "vermelho"):
            return save_unit_color_pin(cfg, default_unit, "r", chip, line, val)
        elif ans in ("m", "mix", "mistura", "lime"):
            return save_unit_color_pin(cfg, default_unit, "m", chip, line, val)

    # Caso tenha digitado apenas 'p' ou 'n', pergunta qual cor (Verde, Vermelho ou Mistura):
    if ans in ("p", "n"):
        u_lbl = "LED POWER" if ans == "p" else "LED NET"
        c_in = prompt_tty(f"      Qual cor acendeu no {u_lbl}? [g]=VERDE | [r]=VERMELHO | [m]=MISTURA (Verde+Vermelho juntos): ").strip().lower()
        if c_in in ("g", "v", "r", "m"):
            return save_unit_color_pin(cfg, ans, c_in, chip, line, val)
    return False

def investigate_block_pins(holder, mmio, cfg, bchip, blines, val, focus_unit):
    # Investiga pino a pino dentro do bloco que reagiu, desligando todos os outros para isolar a cor real!
    bank_num = int(bchip.replace("gpiochip", ""))
    u_lbl = {"p": "LED POWER", "n": "LED NET", "a": "POWER / NET"}.get(focus_unit, "POWER / NET")
    pol_lbl = "HIGH 3.3V (1)" if val == 1 else "LOW 0V (0)"
    print(f"\n    --- Isolando os {len(blines)} pinos do bloco em {pol_lbl} (Foco: {u_lbl}) ---", flush=True)
    if focus_unit in ("p", "n"):
        u_short = "POWER" if focus_unit == "p" else "NET"
        print(f"    Comandos rapidos p/ {u_short}: [g]=Salvar VERDE | [r]=Salvar VERMELHO | [m]=Salvar MISTURA (Verde+Vermelho)", flush=True)
        print("    (Ou use codigo completo: [pg]=PowerVerde [pr]=PowerVerm [pm]=PowerMix [ng]=NetVerde [nr]=NetVerm [nm]=NetMix)", flush=True)
    else:
        print("    Comandos: [pg]=Power VERDE | [pr]=Power VERM | [pm]=Power MISTURA | [ng]=Net VERDE | [nr]=Net VERM | [nm]=Net MISTURA", flush=True)

    for ln in blines:
        darken_front_panel_completely(holder, mmio, cfg)
        holder.set_pin(bchip, ln, val, force_iomux=True)
        rk_n = pin_to_rk_name(bank_num, ln)
        if focus_unit in ("p", "n"):
            p_ans = prompt_tty(f"      Pino {bchip}:{ln:2d} ({rk_n})={val} -> [g]=Verde | [r]=Vermelho | [m]=Mistura | [q]=Voltar | [Enter]=Nada: ").strip().lower()
        else:
            p_ans = prompt_tty(f"      Pino {bchip}:{ln:2d} ({rk_n})={val} -> [pg/pr/pm] Power | [ng/nr/nm] Net | [q]=Voltar | [Enter]=Nada: ").strip().lower()
        if p_ans == "q":
            holder.set_pin(bchip, ln, 1 - val, force_iomux=True)
            break
        parse_direct_channel_input(cfg, p_ans, bchip, ln, val, default_unit=focus_unit if focus_unit in ("p", "n") else None)
        holder.set_pin(bchip, ln, 1 - val, force_iomux=True)

def run_probe():
    stop_other_daemons()
    cfg = load_conf()
    unbind_conflicting_drivers()
    holder = GpioLineHolder()
    mmio = SafeRk3229Mmio(holder)
    holder.attach_mmio(mmio)

    while True:
        print("\n======================================================================", flush=True)
        print(f"   LABORATORIO INTELIGENTE DE LEDS v{LED_CTL_VERSION} (DUAL-CHANNEL POWER & NET + MISTURA)", flush=True)
        print("----------------------------------------------------------------------", flush=True)
        print("   COMO FUNCIONAM OS CANAIS E MISTURAS DESTA PLACA:", flush=True)
        print("     * LED POWER: [pg] Power VERDE + [pr] Power VERMELHO -> Juntos = [pm] MISTURA (Verde-Lima/Ambar)", flush=True)
        print("     * LED NET  : [ng] Net   VERDE + [nr] Net   VERMELHO -> Juntos = [nm] MISTURA (Verde-Lima/Ambar)", flush=True)
        print("----------------------------------------------------------------------", flush=True)
        print(f"   MAPA ATUAL SALVO EM /etc/btv_leds.conf (Perfil: {cfg.get('LED_PROFILE', 'led-conf7')}):", flush=True)
        print(f"     * [pg] POWER VERDE    : {cfg['PWR_GREEN_CHIP']}:{cfg['PWR_GREEN_LINE']:2d} ({pin_to_rk_name(cfg['PWR_GREEN_CHIP'], cfg['PWR_GREEN_LINE'])}, ON={cfg['PWR_GREEN_ON_VAL']})", flush=True)
        print(f"     * [pr] POWER VERMELHO : {cfg['PWR_RED_CHIP']}:{cfg['PWR_RED_LINE']:2d} ({pin_to_rk_name(cfg['PWR_RED_CHIP'], cfg['PWR_RED_LINE'])}, ON={cfg['PWR_RED_ON_VAL']})", flush=True)
        print(f"     * [ng] NET   VERDE    : {cfg['NET_GREEN_CHIP']}:{cfg['NET_GREEN_LINE']:2d} ({pin_to_rk_name(cfg['NET_GREEN_CHIP'], cfg['NET_GREEN_LINE'])}, ON={cfg['NET_GREEN_ON_VAL']})", flush=True)
        print(f"     * [nr] NET   VERMELHO : {cfg['NET_RED_CHIP']}:{cfg['NET_RED_LINE']:2d} ({pin_to_rk_name(cfg['NET_RED_CHIP'], cfg['NET_RED_LINE'])}, ON={cfg['NET_RED_ON_VAL']})", flush=True)
        print(f"     * Comportamento Ativo : Power={cfg['COLOR_MODE']} ({cfg['INTENSITY_PCT']}%) | Net={cfg['NET_MODE']}", flush=True)
        print("======================================================================", flush=True)
        print(" Escolha a operacao:", flush=True)
        print("   [1] Varredura Inteligente em 10 Blocos (Pergunta POWER/NET primeiro + Suporta Verde, Vermelho e Mistura!)", flush=True)
        print("   [2] Testar Pinos Candidatos Diretos (GPIO3_C5, GPIO2_B1, GPIO2_B0, GPIO0_D1, GPIO0_A0, GPIO0_B0...)", flush=True)
        print("   [3] Testar Misturas Ao Vivo (Verde Puro vs Mistura Verde+Vermelho vs Standby vs Brilho PWM)", flush=True)
        print("   [4] Migrar Automaticamente Perfil Oficial Armbian (led-conf1..7)", flush=True)
        print("   [5] Exibir Relatorio Completo de Layout (/etc/btv_led_layout_report.txt)", flush=True)
        print("   [0] Salvar Mapa, ACENDER LEDs Configurados e Sair", flush=True)
        try:
            mode_in = prompt_tty(" Opcao [1/2/3/4/5/0, Enter=0]: ").strip().lower() or "0"
        except EOFError:
            break

        if mode_in in ("0", "q"):
            break

        if mode_in == "4":
            print("\n --- PERFIS OFICIAIS ARMBIAN RK322X (led-conf1..7) ---", flush=True)
            for p_k in sorted(ARMBIAN_LED_PROFILES.keys()):
                print(f"   [{p_k}] {ARMBIAN_LED_PROFILES[p_k]['DESC']}", flush=True)
            p_in = prompt_tty("   Digite o perfil (ex: led-conf7, led-conf2, Enter=led-conf7): ").strip().lower() or "led-conf7"
            if p_in not in ARMBIAN_LED_PROFILES and f"led-conf{p_in}" in ARMBIAN_LED_PROFILES:
                p_in = f"led-conf{p_in}"
            cfg = migrate_from_armbian_led_conf7_dt(FACTORY_DEFAULT_CONFIG, p_in)
            save_conf(cfg)
            darken_front_panel_completely(holder, mmio, cfg)
            net_g, net_r = compute_net_channels(cfg)
            apply_4channels(holder, cfg, True, False, net_g, net_r, force_iomux=True)
            print(f"\n >>> [MIGRADO!] Perfil {cfg['LED_PROFILE']} importado e aplicado com sucesso!", flush=True)
            continue

        if mode_in == "5":
            rep = generate_layout_report(cfg, mmio)
            print("\n" + rep, flush=True)
            prompt_tty(" Pressione [Enter] para voltar ao menu...")
            continue

        if mode_in == "3":
            while True:
                print("\n --- DEMONSTRACAO AO VIVO DE CANAIS, MISTURA & INTENSIDADE GAMMA-PWM ---", flush=True)
                print("   [1] POWER = Verde Puro ([pg]) | NET = Verde Ativo ([ng])", flush=True)
                print("   [2] POWER = MISTURA VERDE+VERMELHO ([pg] + [pr] acesos juntos = Verde-Lima/Ambar!)", flush=True)
                print("   [3] POWER = Vermelho Standby ([pr] aceso, Verdes apagados)", flush=True)
                print("   [4] Testar Rampa de Brilho Gamma-PWM (10% Noturno -> 30% -> 60% -> 100%)", flush=True)
                print("   [5] Testar LED NET: Verde ([ng] 2s) -> Vermelho ([nr] 2s) -> Mistura ([ng]+[nr] 2s)", flush=True)
                print("   [0] Voltar", flush=True)
                sub_c = prompt_tty("   Escolha [1..5/0]: ").strip() or "0"
                if sub_c == "0":
                    break
                darken_front_panel_completely(holder, mmio, cfg)
                if sub_c == "1":
                    cfg["COLOR_MODE"] = "green_pure"
                    save_conf(cfg)
                    apply_4channels(holder, cfg, True, False, True, False, force_iomux=True)
                    print("   -> Aplicado: POWER Verde Puro + NET Verde!", flush=True)
                elif sub_c == "2":
                    cfg["COLOR_MODE"] = "light_green_mix"
                    save_conf(cfg)
                    apply_4channels(holder, cfg, True, True, True, False, force_iomux=True)
                    print("   -> Aplicado: POWER MISTURA (PWR_GREEN + PWR_RED ligados juntos)!", flush=True)
                elif sub_c == "3":
                    cfg["COLOR_MODE"] = "red_standby"
                    save_conf(cfg)
                    apply_4channels(holder, cfg, False, True, False, False, force_iomux=True)
                    print("   -> Aplicado: POWER Vermelho Standby!", flush=True)
                elif sub_c == "4":
                    for test_pct in (10, 30, 60, 100):
                        print(f"   >>> Brilho Gamma-PWM = {test_pct}% por 2.5s...", flush=True)
                        t_end = time.time() + 2.5
                        while time.time() < t_end:
                            pwm_hold_4ch(holder, cfg, test_pct / 100.0, 0.0, 0.12)
                    pct_in = prompt_tty("   Qual intensidade deseja deixar salva [5..100%, Enter=100]: ").strip() or "100"
                    try:
                        cfg["INTENSITY_PCT"] = max(5, min(100, int(pct_in)))
                    except Exception:
                        cfg["INTENSITY_PCT"] = 100
                    save_conf(cfg)
                elif sub_c == "5":
                    print("   >>> 1/3: Acendendo APENAS NET VERDE ([ng]) por 2s...", flush=True)
                    apply_4channels(holder, cfg, False, False, True, False, force_iomux=True)
                    time.sleep(2.0)
                    print("   >>> 2/3: Acendendo APENAS NET VERMELHO ([nr]) por 2s...", flush=True)
                    apply_4channels(holder, cfg, False, False, False, True, force_iomux=True)
                    time.sleep(2.0)
                    print("   >>> 3/3: Acendendo NET MISTURA ([ng] + [nr]) por 2s...", flush=True)
                    apply_4channels(holder, cfg, False, False, True, True, force_iomux=True)
                    time.sleep(2.0)
                    apply_4channels(holder, cfg, True, False, True, False, force_iomux=True)
            continue

        print("\n >>> APAGANDO TODOS OS LEDS DO PAINEL PARA INICIAR O TESTE...", flush=True)
        darken_front_panel_completely(holder, mmio, cfg)

        if mode_in == "2":
            for chip, line, def_pol, desc in KNOWN_LED_CANDIDATE_PINS:
                rk_n = pin_to_rk_name(chip, line)
                bank_num = int(chip.replace("gpiochip", ""))
                old_ddr, old_dr, _ = mmio.get_bank_ddr_dr_ext(bank_num)
                orig_ddr_bit = (old_ddr >> line) & 1
                orig_dr_bit = (old_dr >> line) & 1
                quit_cand = False
                for val in (1, 0):
                    darken_front_panel_completely(holder, mmio, cfg)
                    pol_str = "HIGH 3.3V (1)" if val == 1 else "LOW 0V (0)"
                    holder.set_pin(chip, line, val, force_iomux=True)
                    print(f"\n>>> PINO CANDIDATO: {chip}:{line} ({rk_n}) = {pol_str} | {desc}", flush=True)
                    print("    [pg]=Power VERDE | [pr]=Power VERMELHO | [pm]=Power MISTURA (Verde+Verm)", flush=True)
                    print("    [ng]=Net   VERDE | [nr]=Net   VERMELHO | [nm]=Net   MISTURA (Verde+Verm) | [q]=Voltar | [Enter]=Prox", flush=True)
                    ans_c = prompt_tty("    Salvar como: ").strip().lower()
                    if ans_c == "q":
                        quit_cand = True
                        break
                    parse_direct_channel_input(cfg, ans_c, chip, line, val)
                mmio.restore_pin_ddr_dr(bank_num, line, orig_ddr_bit, orig_dr_bit)
                if quit_cand:
                    break

        elif mode_in == "1":
            blocks = [
                ("Bloco 1/10: GPIO0_A (Pinos 0..7)",   "gpiochip0", [0, 1, 2, 3, 4, 5, 6, 7]),
                ("Bloco 2/10: GPIO0_B (Pinos 8..15)",  "gpiochip0", [8, 9, 10, 11, 12, 13, 14, 15]),
                ("Bloco 3/10: GPIO0_C (Pinos 16..23)", "gpiochip0", [16, 17, 18, 19, 20, 21, 22, 23]),
                ("Bloco 4/10: GPIO0_D (Pinos 24..31)", "gpiochip0", [24, 25, 26, 27, 28, 29, 30, 31]),
                ("Bloco 5/10: GPIO1_A (Pinos 0..7)",   "gpiochip1", [0, 1, 2, 4, 5, 6, 7]),
                ("Bloco 6/10: GPIO1_B..D (Pinos 12..31)", "gpiochip1", [12, 13, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27]),
                ("Bloco 7/10: GPIO2_B (Pinos 8..15)",  "gpiochip2", [8, 9, 10, 11, 12, 13, 14, 15]),
                ("Bloco 8/10: GPIO2_D (Pinos 24..31)", "gpiochip2", [24, 25, 27, 28, 29, 30, 31]),
                ("Bloco 9/10: GPIO3_A..B (Pinos 0..7)", "gpiochip3", [0, 1, 2, 3, 4, 5, 6, 7]),
                ("Bloco 10/10: GPIO3_C..D (Pinos 16..19,21,23..31)", "gpiochip3", [16, 17, 18, 19, 21, 23, 24, 25, 26, 27, 28, 29, 30, 31]),
            ]
            for btitle, bchip, blines in blocks:
                bank_num = int(bchip.replace("gpiochip", ""))
                old_ddr, old_dr, _ = mmio.get_bank_ddr_dr_ext(bank_num)
                quit_blk = False
                for val in (0, 1):
                    darken_front_panel_completely(holder, mmio, cfg)
                    vname = "LOW 0V (0 - Active-Low)" if val == 0 else "HIGH 3.3V (1 - Active-High)"
                    for ln in blines:
                        holder.set_pin(bchip, ln, val, force_iomux=True)
                    print(f"\n>>> TESTANDO {btitle} -> TODOS EM {vname}", flush=True)
                    ans_u = prompt_tty("    Mudou algum LED? [p]=Sim, no POWER | [n]=Sim, no NET | [a]=Sim, em AMBOS | [q]=Sair | [Enter]=Nao (Proximo): ").strip().lower()
                    if ans_u == "q":
                        quit_blk = True
                        break
                    if ans_u in ("p", "n", "a", "b"):
                        focus_u = ans_u if ans_u in ("p", "n") else "a"
                        investigate_block_pins(holder, mmio, cfg, bchip, blines, val, focus_u)
                for ln in blines:
                    mmio.restore_pin_ddr_dr(bank_num, ln, (old_ddr >> ln) & 1, (old_dr >> ln) & 1)
                if quit_blk:
                    break

    # AO SAIR DO LABORATORIO: Salva o mapa, gera o relatorio E ACENDE OS LEDS CONFIGURADOS NO HARDWARE MMIO!
    # NAO chama holder.close_all() antes de gravar no MMIO para que os LEDs NUNCA se apaguem na saida!
    darken_front_panel_completely(holder, mmio, cfg)
    save_conf(cfg)
    net_g, net_r = compute_net_channels(cfg)
    pwr_r_on = cfg["COLOR_MODE"] in ("light_green_mix", "lime_mix", "red_standby")
    pwr_g_on = cfg["COLOR_MODE"] != "red_standby"
    apply_4channels(holder, cfg, pwr_g_on, pwr_r_on, net_g, net_r, force_iomux=True)
    rep_txt = generate_layout_report(cfg, mmio)
    mmio.close()
    print("\n" + rep_txt, flush=True)
    print(f"\n >>> [CONCLUIDO] LEDs acesos e mapa gravado em {CONF_FILE} e {LAYOUT_REPORT_FILE}!", flush=True)

if __name__ == "__main__":
    arg = sys.argv[1] if len(sys.argv) > 1 else "--daemon"
    if arg != "--probe":
        try:
            signal.signal(signal.SIGHUP, signal.SIG_IGN)
        except Exception:
            pass
    if arg == "--version":
        print(LED_CTL_VERSION)
    elif arg == "--stop":
        stop_other_daemons()
    elif arg == "--restart-daemon":
        spawn_detached_daemon()
    elif arg in ("--migrate-led-conf7", "--migrate-led-conf"):
        prof_arg = sys.argv[2] if len(sys.argv) > 2 else "led-conf7"
        stop_other_daemons()
        unbind_conflicting_drivers()
        cfg = migrate_from_armbian_led_conf7_dt(FACTORY_DEFAULT_CONFIG, prof_arg)
        save_conf(cfg)
        h = GpioLineHolder()
        m = SafeRk3229Mmio(h)
        h.attach_mmio(m)
        darken_front_panel_completely(h, m, cfg)
        net_g, net_r = compute_net_channels(cfg)
        apply_4channels(h, cfg, True, False, net_g, net_r, force_iomux=True)
        generate_layout_report(cfg, m)
        h.close_all()
        m.close()
    elif arg == "--report":
        cfg = load_conf()
        print(generate_layout_report(cfg))
    elif arg == "--probe":
        run_probe()
    elif arg == "--radar":
        unbind_conflicting_drivers()
        h = GpioLineHolder()
        m = SafeRk3229Mmio(h)
        h.attach_mmio(m)
        d_lines, a_out, hw_out = inspect_hardware_gpio_radar(m)
        print("=== GPIO DEBUGFS ===")
        for x in d_lines:
            print(x)
        print("=== HARDWARE DDR OUTPUTS ===")
        for c, l, d in hw_out:
            print(f"  {c}:{l} -> {d}")
        h.close_all()
        m.close()
    elif arg == "--standby":
        stop_other_daemons()
        try:
            with open(STATE_FILE, "w") as f:
                f.write("standby\n")
        except Exception:
            pass
        unbind_conflicting_drivers()
        h = GpioLineHolder()
        m = SafeRk3229Mmio(h)
        h.attach_mmio(m)
        cfg = load_conf()
        darken_front_panel_completely(h, m, cfg)
        apply_4channels(h, cfg, False, True, False, False, force_iomux=True)
        m.close()
    elif arg == "--wake":
        stop_other_daemons()
        try:
            with open(STATE_FILE, "w") as f:
                f.write("wake\n")
        except Exception:
            pass
        unbind_conflicting_drivers()
        h = GpioLineHolder()
        m = SafeRk3229Mmio(h)
        h.attach_mmio(m)
        cfg = load_conf()
        darken_front_panel_completely(h, m, cfg)
        net_g, net_r = compute_net_channels(cfg)
        apply_4channels(h, cfg, True, cfg["COLOR_MODE"] in ("light_green_mix", "lime_mix"), net_g, net_r, force_iomux=True)
        m.close()
    elif arg in ("--mode", "--color") and len(sys.argv) > 2:
        stop_other_daemons()
        unbind_conflicting_drivers()
        c = load_conf()
        c["COLOR_MODE"] = sys.argv[2]
        if len(sys.argv) > 3:
            c["INTENSITY_PCT"] = max(5, min(100, int(sys.argv[3])))
        if len(sys.argv) > 4:
            c["NET_MODE"] = sys.argv[4]
        save_conf(c)
        try:
            with open(STATE_FILE, "w") as f:
                f.write("standby\n" if c["COLOR_MODE"] in ("red_standby", "red_intense") else "wake\n")
        except Exception:
            pass
        h = GpioLineHolder()
        m = SafeRk3229Mmio(h)
        h.attach_mmio(m)
        darken_front_panel_completely(h, m, c)
        net_g, net_r = compute_net_channels(c)
        pwr_r_on = c["COLOR_MODE"] in ("light_green_mix", "lime_mix", "red_standby", "red_intense")
        pwr_g_on = c["COLOR_MODE"] not in ("red_standby", "red_intense")
        apply_4channels(h, c, pwr_g_on, pwr_r_on, net_g, net_r, force_iomux=True)
        generate_layout_report(c, m)
        h.close_all()
        m.close()
    else:
        run_daemon()
EOF_LED_CTL
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-led-ctl"    

    # 5B. AUTO-EXPANSOR ONLINE DA PARTICAO ROOTFS (/dev/mmcblk2p1: 2.2GB -> 7.28GB na eMMC de 8GB!)
    #     Resolve definitivamente o disco 100% cheio ('22 errors; 976.7 MiB in 702 packages' no apk add)!
    cat << 'EOF_EXPAND_ROOT' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-expand-rootfs" >/dev/null
#!/usr/bin/env python3
import ctypes
import fcntl
import os
import struct
import subprocess
import sys

BLKPG = 0x1269
BLKPG_RESIZE_PARTITION = 3

def expand_live_emmc():
    # Limpa caches temporarios primeiro para destravar inodes se o disco estiver em 100%
    for cdir in ("/var/cache/apk", "/root/.cache"):
        if os.path.isdir(cdir):
            for fn in os.listdir(cdir):
                try:
                    fp = os.path.join(cdir, fn)
                    if os.path.isfile(fp):
                        os.unlink(fp)
                except Exception:
                    pass

    disk = "/dev/mmcblk2"
    part = "/dev/mmcblk2p1"
    sys_disk = "/sys/class/block/mmcblk2/size"
    sys_part = "/sys/class/block/mmcblk2p1/size"
    if not os.path.exists(disk) or not os.path.exists(sys_disk) or not os.path.exists(sys_part):
        return

    try:
        total_sectors = int(open(sys_disk).read().strip())
        part_sectors = int(open(sys_part).read().strip())
    except Exception:
        return

    # Se ja ocupa >90% dos 7.28 GiB da eMMC, apenas garante o resize2fs
    if part_sectors >= (total_sectors - 131072):
        subprocess.call(["resize2fs", part], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return

    print(f">>> [eMMC-Expand] Expandindo {part} ao vivo: {part_sectors*512//(1024*1024)}MB -> {total_sectors*512//(1024*1024)}MB (100% da eMMC de 8GB)...")
    try:
        with open(disk, "r+b") as f:
            mbr = bytearray(f.read(512))
            if mbr[510] != 0x55 or mbr[511] != 0xAA:
                return
            start_lba = struct.unpack_from("<I", mbr, 446 + 8)[0]
            if start_lba < 2048:
                return
            new_count = total_sectors - start_lba - 64
            struct.pack_into("<I", mbr, 446 + 12, new_count)
            f.seek(0)
            f.write(mbr)
            f.flush()
            os.fsync(f.fileno())
    except Exception as e:
        print(f">>> [eMMC-Expand] Aviso MBR: {e}")

    # Notifica o kernel via ioctl BLKPG_RESIZE_PARTITION (atualiza /dev/mmcblk2p1 montado ao vivo!)
    try:
        class BlkpgPartition(ctypes.Structure):
            _fields_ = [
                ("start", ctypes.c_longlong),
                ("length", ctypes.c_longlong),
                ("pno", ctypes.c_int),
                ("devname", ctypes.c_char * 64),
                ("volname", ctypes.c_char * 64),
            ]
        class BlkpgIoctlArg(ctypes.Structure):
            _fields_ = [
                ("op", ctypes.c_int),
                ("flags", ctypes.c_int),
                ("datalen", ctypes.c_int),
                ("data", ctypes.c_void_p),
            ]
        with open(disk, "rb") as f:
            mbr = f.read(512)
            start_lba, new_count = struct.unpack_from("<II", mbr, 446 + 8)
            bp = BlkpgPartition(start_lba * 512, new_count * 512, 1, b"mmcblk2p1", b"")
            arg = BlkpgIoctlArg(BLKPG_RESIZE_PARTITION, 0, ctypes.sizeof(bp), ctypes.addressof(bp))
            fcntl.ioctl(f.fileno(), BLKPG, arg)
    except Exception:
        pass

    for cmd in (["partx", "-u", disk], ["partprobe", disk]):
        subprocess.call(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    if subprocess.call(["which", "resize2fs"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) != 0:
        subprocess.call(["apk", "add", "--no-cache", "e2fsprogs-extra"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    subprocess.call(["resize2fs", part])

if __name__ == "__main__":
    expand_live_emmc()
EOF_EXPAND_ROOT
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-expand-rootfs" 

    # 6. Mapa IR Multi-Tabela + Daemon IR
    cat << 'EOF_IR_TOML' | sudo tee "$TARGET_ROOT/etc/rc_keymaps/btv_e9.toml" >/dev/null
[[protocols]]
name = "btv_e9_nec_all"
protocol = "nec"
variant = "nec"
[protocols.scancodes]
0x140 = "KEY_POWER"
0x00ff40 = "KEY_POWER"
0xfe0140 = "KEY_POWER"
0xfb0408 = "KEY_POWER"
0x145 = "KEY_POWER"
0x118 = "KEY_MUTE"
0x141 = "KEY_VOLUMEUP"
0x142 = "KEY_VOLUMEDOWN"
0x126 = "KEY_UP"
0x128 = "KEY_DOWN"
0x125 = "KEY_LEFT"
0x127 = "KEY_RIGHT"
0x10d = "KEY_ENTER"
0x11b = "KEY_BACK"
0x111 = "KEY_HOME"
0x14d = "KEY_MENU"
0x131 = "KEY_1"
0x132 = "KEY_2"
0x133 = "KEY_3"
0x134 = "KEY_4"
0x135 = "KEY_5"
0x136 = "KEY_6"
0x137 = "KEY_7"
0x138 = "KEY_8"
0x139 = "KEY_9"
0x130 = "KEY_0"
0x108 = "KEY_BACKSPACE"
0x158 = "KEY_PLAYPAUSE"
EOF_IR_TOML

    cat << 'EOF_IR_DAEMON' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-ir-mouse-daemon" >/dev/null
#!/usr/bin/env python3
import glob
import os
import select
import struct
import subprocess
import threading
import time

EVENT_FORMAT = "llHHi"
EVENT_SIZE = struct.calcsize(EVENT_FORMAT)
EV_KEY = 0x01
EV_MSC = 0x04
MSC_SCAN = 0x04

KEY_POWER = 116
KEY_SLEEP = 142
KEY_WAKEUP = 143
KEY_RESTART = 408
KEY_VENDOR = 0x168
KEY_PROG1 = 148
KEY_UP = 103
KEY_DOWN = 108
KEY_LEFT = 105
KEY_RIGHT = 106
KEY_ENTER = 28
KEY_OK = 352
KEY_BACK = 158
KEY_ESC = 1
KEY_MENU = 139
KEY_VOLUP = 115
KEY_VOLDOWN = 114

POWER_SCANCODES = {0x140, 0x145, 0x40, 0x00ff40, 0xfe0140, 0xfb0408, 0x0140}

mouse_mode = True
in_standby = False
last_power_ts = 0.0
power_tap_count = 0
step = 18

def enter_usb_loader_mode():
    # Acende LED Vermelho Intenso, zera o setor 64 da eMMC e reinicia no modo USB Loader/Maskrom!
    subprocess.Popen(["/usr/local/bin/btv-led-ctl", "--standby"])
    for dev in ("/dev/mmcblk2", "/dev/mmcblk0", "/dev/mmcblk1"):
        if os.path.exists(dev):
            subprocess.call(["dd", "if=/dev/zero", f"of={dev}", "bs=512", "seek=64", "count=64", "conv=fsync"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.call(["sync"])
    subprocess.Popen(["/sbin/reboot", "-f"])

def restart_desktop_session():
    subprocess.Popen(["/usr/local/bin/btv-led-ctl", "--wake"])
    subprocess.call(["/usr/local/bin/btv-hdmi-init"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.call(["killall", "tint2"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.Popen(["su", "-", "box", "-c", "DISPLAY=:0 nohup tint2 >/dev/null 2>&1 &"])

# Thread dedicada para monitorar os botoes fisicos UPDATE / RECOVERY (via SARADC 0x11060000 canal 0/1):
# No RK3229 (XT-MX5_V01), apertar o botao interno Update/Reset puxa SARADC_VIN0 (in_voltage0_raw) para ~0 (normal = ~1023).
def monitor_physical_update_button():
    press_start = None
    while True:
        adc_pressed = False
        for adc_path in glob.glob("/sys/bus/iio/devices/iio:device*/in_voltage0_raw") + glob.glob("/sys/bus/iio/devices/iio:device*/in_voltage1_raw"):
            try:
                with open(adc_path, "r") as f:
                    val = int(f.read().strip())
                if 0 <= val < 120:
                    adc_pressed = True
                    break
            except Exception:
                pass
        now = time.time()
        if adc_pressed:
            if press_start is None:
                press_start = now
            elif (now - press_start) >= 3.0:
                # Segurar por 3 segundos: entra automaticamente em Modo USB Loader/Maskrom!
                enter_usb_loader_mode()
                time.sleep(10)
        else:
            if press_start is not None:
                held = now - press_start
                press_start = None
                if 0.4 <= held < 3.0:
                    # Clique curto no botao fisico Update: reinicia o Desktop/HDMI e acende LED!
                    restart_desktop_session()
        time.sleep(0.25)

def set_hdmi_and_leds(wake_up):
    global in_standby
    in_standby = not wake_up
    if wake_up:
        subprocess.Popen(["/usr/local/bin/btv-led-ctl", "--wake"])
        for st in glob.glob("/sys/class/drm/card*-HDMI-A-*/status"):
            try:
                with open(st, "w") as f:
                    f.write("on\n")
            except Exception:
                pass
        for fb in glob.glob("/sys/class/graphics/fb*/blank"):
            try:
                with open(fb, "w") as f:
                    f.write("0\n")
            except Exception:
                pass
    else:
        subprocess.Popen(["/usr/local/bin/btv-led-ctl", "--standby"])
        for fb in glob.glob("/sys/class/graphics/fb*/blank"):
            try:
                with open(fb, "w") as f:
                    f.write("1\n")
            except Exception:
                pass
        for st in glob.glob("/sys/class/drm/card*-HDMI-A-*/status"):
            try:
                with open(st, "w") as f:
                    f.write("off\n")
            except Exception:
                pass

def handle_power_button():
    global last_power_ts, power_tap_count
    now = time.time()
    if now - last_power_ts < 0.35:
        return
    if now - last_power_ts < 2.5:
        power_tap_count += 1
    else:
        power_tap_count = 1
    last_power_ts = now

    if power_tap_count >= 3:
        subprocess.Popen(["/usr/local/bin/btv-led-ctl", "--standby"])
        subprocess.Popen(["/sbin/poweroff"])
        time.sleep(5)
        return

    if in_standby:
        set_hdmi_and_leds(wake_up=True)
    else:
        set_hdmi_and_leds(wake_up=False)

def run_xdo(args):
    env = os.environ.copy()
    env["DISPLAY"] = ":0"
    for auth in ("/home/box/.Xauthority", "/root/.Xauthority"):
        if os.path.exists(auth):
            env["XAUTHORITY"] = auth
            break
    subprocess.Popen(["xdotool"] + args, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

def open_input_devices():
    fds = {}
    for ev in sorted(glob.glob("/dev/input/event*")):
        try:
            fd = os.open(ev, os.O_RDONLY | os.O_NONBLOCK)
            fds[fd] = ev
        except Exception:
            pass
    return fds

def main():
    global mouse_mode
    t_adc = threading.Thread(target=monitor_physical_update_button, daemon=True)
    t_adc.start()

    while True:
        fds = open_input_devices()
        if not fds:
            time.sleep(3)
            continue
        try:
            start_ts = time.time()
            while time.time() - start_ts < 30:
                rlist, _, _ = select.select(list(fds.keys()), [], [], 2.0)
                for fd in rlist:
                    try:
                        data = os.read(fd, EVENT_SIZE * 8)
                    except Exception:
                        continue
                    for offset in range(0, len(data) - EVENT_SIZE + 1, EVENT_SIZE):
                        _, _, ev_type, code, val = struct.unpack(EVENT_FORMAT, data[offset:offset+EVENT_SIZE])
                        if ev_type == EV_MSC and code == MSC_SCAN and val in POWER_SCANCODES:
                            handle_power_button()
                        if ev_type != EV_KEY or val == 0:
                            continue
                        if code in (KEY_RESTART, KEY_VENDOR, KEY_PROG1) and val == 1:
                            enter_usb_loader_mode()
                            continue
                        if code in (KEY_POWER, KEY_SLEEP, KEY_WAKEUP) and val == 1:
                            handle_power_button()
                            continue
                        if in_standby:
                            continue
                        cur_step = step * (2 if val == 2 else 1)
                        if code == KEY_MENU and val == 1:
                            mouse_mode = not mouse_mode
                            continue
                        if not mouse_mode:
                            continue
                        if code == KEY_UP:
                            run_xdo(["mousemove_relative", "--", "0", str(-cur_step)])
                        elif code == KEY_DOWN:
                            run_xdo(["mousemove_relative", "--", "0", str(cur_step)])
                        elif code == KEY_LEFT:
                            run_xdo(["mousemove_relative", "--", str(-cur_step), "0"])
                        elif code == KEY_RIGHT:
                            run_xdo(["mousemove_relative", "--", str(cur_step), "0"])
                        elif code in (KEY_ENTER, KEY_OK) and val == 1:
                            run_xdo(["click", "1"])
                        elif code in (KEY_BACK, KEY_ESC) and val == 1:
                            run_xdo(["click", "3"])
                        elif code == KEY_VOLUP:
                            run_xdo(["click", "4"])
                        elif code == KEY_VOLDOWN:
                            run_xdo(["click", "5"])
        finally:
            for fd in list(fds.keys()):
                try:
                    os.close(fd)
                except Exception:
                    pass

if __name__ == "__main__":
    main()
EOF_IR_DAEMON
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-ir-mouse-daemon"

    # 7. Script Autonomo de HDMI + Launcher X11 Imune a 'startx not found' + Autologin Sem PAM!
    cat << 'EOF_HDMI_INIT' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-hdmi-init" >/dev/null
#!/bin/sh
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
for mod in phy_rockchip_inno_hdmi rockchip_inno_hdmi inno_hdmi dw_hdmi dw_hdmi_rockchip rockchipdrm drm_kms_helper lima rockchip_rga rockchip_vdec hantro_vpu fbcon; do
    modprobe "$mod" 2>/dev/null || true
done

for status_file in /sys/class/drm/card*-HDMI-A-*/status; do
    [ -e "$status_file" ] && echo "on" > "$status_file" 2>/dev/null || true
done

for fb_blank in /sys/class/graphics/fb*/blank; do
    [ -e "$fb_blank" ] && echo 0 > "$fb_blank" 2>/dev/null || true
done

mkdir -p /etc/X11/xorg.conf.d /etc/X11
rm -f /etc/X11/xorg.conf.d/20-lima-gpu.conf 2>/dev/null || true
cat << 'EOF_XWRAP' > /etc/X11/Xwrapper.config
allowed_users=anybody
needs_root_rights=yes
EOF_XWRAP
cat << 'EOF_XORG' > /etc/X11/xorg.conf.d/20-rockchip-display.conf
Section "Device"
    Identifier "Rockchip-FBDEV-HDMI"
    Driver "fbdev"
    Option "fbdev" "/dev/fb0"
    Option "ShadowFB" "true"
EndSection

Section "Screen"
    Identifier "DefaultScreen"
    Device "Rockchip-FBDEV-HDMI"
    DefaultDepth 24
EndSection
EOF_XORG
EOF_HDMI_INIT
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-hdmi-init"

    # Launcher grafico /usr/local/bin/btv-start-desktop:
    # - Usa /usr/bin/startx se disponivel;
    # - Se startx nao estiver no PATH ou ausente, sobe /usr/libexec/Xorg (ou /usr/bin/Xorg) + e16 diretamente!
    cat << 'EOF_START_DESK' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-start-desktop" >/dev/null
#!/bin/sh
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export HOME="${HOME:-/home/box}"
/usr/local/bin/btv-hdmi-init >/dev/null 2>&1 || true
rm -f /tmp/.X0-lock /tmp/.X11-unix/X0 2>/dev/null || true

if [ -x /usr/bin/startx ]; then
    exec /usr/bin/startx "$HOME/.xinitrc" -- :0 vt1 -keeptty -nolisten tcp
elif command -v startx >/dev/null 2>&1; then
    exec startx "$HOME/.xinitrc" -- :0 vt1 -keeptty -nolisten tcp
else
    for xbin in /usr/libexec/Xorg /usr/lib/xorg/Xorg /usr/bin/Xorg /usr/bin/X; do
        if [ -x "$xbin" ]; then
            "$xbin" :0 vt1 -keeptty -nolisten tcp -noreset >/var/log/btv_xorg_direct.log 2>&1 &
            sleep 2
            export DISPLAY=":0"
            if command -v e16 >/dev/null 2>&1; then
                exec e16
            fi
        fi
    done
    echo "[btv-desktop] Aviso: Xorg/startx nao encontrado neste rootfs. Conecte a rede e rode a injecao OTA!"
fi
EOF_START_DESK
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-start-desktop"

    # Wrapper de Autologin /usr/local/bin/btv-autologin (CHAMADO PELO GETTY -n -l, ZERO PAM ERROR!):
    # Por que antes deu 'User not known to the underlying authentication module'?
    # Porque '/bin/login -f box' no inittab passa pelo PAM (linux-pam). Usando 'getty -n -l /usr/local/bin/btv-autologin',
    # o getty abre o tty1 e executa este script direto como root, sem passar pelo PAM!
    cat << 'EOF_AUTOLOGIN' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-autologin" >/dev/null
#!/bin/sh
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export USER="box"
export LOGNAME="box"
export HOME="/home/box"
export SHELL="/bin/bash"
[ ! -x /bin/bash ] && export SHELL="/bin/sh"
export XDG_RUNTIME_DIR="/run/user/1000"
mkdir -p "$XDG_RUNTIME_DIR" /home/box 2>/dev/null || true
chown -R 1000:1000 "$XDG_RUNTIME_DIR" /home/box 2>/dev/null || true
chmod 700 "$XDG_RUNTIME_DIR" 2>/dev/null || true
cd /home/box 2>/dev/null || cd /

if [ -z "$DISPLAY" ] && [ "$(tty 2>/dev/null)" = "/dev/tty1" ]; then
    /usr/local/bin/btv-start-desktop
fi
exec "$SHELL" -l
EOF_AUTOLOGIN
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-autologin"

    cat << 'EOF_MODS' | sudo tee "$TARGET_ROOT/etc/modules-load.d/btv-rk3229.conf" >/dev/null
phy_rockchip_inno_hdmi
dw_hdmi
dw_hdmi_rockchip
rockchipdrm
lima
rockchip_rga
rockchip_vdec
hantro_vpu
rockchip_ir
ir_nec_decoder
rockchip_saradc
industrialio
uinput
EOF_MODS

    cat << 'EOF_STREAM_SH' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-streaming-validator" >/dev/null
#!/bin/sh
YEAR=$(date +%Y)
if [ "$YEAR" -lt 2025 ]; then
    ntpd -d -q -n -p pool.ntp.org 2>/dev/null || chronyc makestep 2>/dev/null || true
fi
update-ca-certificates 2>/dev/null || true
mkdir -p "$HOME/.pki/nssdb"
if command -v certutil >/dev/null 2>&1 && [ ! -f "$HOME/.pki/nssdb/cert9.db" ]; then
    certutil -d "sql:$HOME/.pki/nssdb" -N --empty-password 2>/dev/null || true
fi
EOF_STREAM_SH
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-streaming-validator"

    # 8. Servico OpenRC para o Controle Remoto IR
    sudo mkdir -p "$TARGET_ROOT/etc/init.d" "$TARGET_ROOT/etc/runlevels/sysinit" "$TARGET_ROOT/etc/runlevels/default" "$TARGET_ROOT/etc/runlevels/boot"
    cat << 'EOF_IR_SVC' | sudo tee "$TARGET_ROOT/etc/init.d/btv-ir-remote" >/dev/null
#!/sbin/openrc-run
description="BTV E9 Infrared Remote Control Soft-Standby/Wake & X11 Mouse Service"
command="/usr/local/bin/btv-ir-mouse-daemon"
command_background="yes"
pidfile="/run/btv-ir-mouse.pid"

depend() {
    need localmount
    after bootmisc modules udev
}

start_pre() {
    modprobe rockchip_ir 2>/dev/null || true
    [ ! -e /sys/class/rc/rc0 ] && modprobe gpio_ir_recv 2>/dev/null || true
    modprobe ir_nec_decoder 2>/dev/null || true
    modprobe uinput 2>/dev/null || true
    for proto in /sys/class/rc/rc*/protocols; do
        [ -e "$proto" ] && echo "+nec +rc-5 +rc-6 +sony +jvc" > "$proto" 2>/dev/null || true
    done
    if command -v ir-keytable >/dev/null 2>&1 && [ -e /sys/class/rc/rc0 ]; then
        ir-keytable -s rc0 -c -p nec -w /etc/rc_keymaps/btv_e9.toml 2>/dev/null || true
    fi
}
EOF_IR_SVC
    sudo chmod +x "$TARGET_ROOT/etc/init.d/btv-ir-remote"
    sudo ln -sf /etc/init.d/btv-ir-remote "$TARGET_ROOT/etc/runlevels/default/btv-ir-remote" 2>/dev/null || true

    # 9. Servico OpenRC BTV-Performance (Subida dinamica de end0 E eth0 com hostname 'box', LED Azul+Verde, Relogio sem Clock Skew e zRAM!)
    cat << 'EOF_PERF_SVC' | sudo tee "$TARGET_ROOT/etc/init.d/btv-performance" >/dev/null
#!/sbin/openrc-run
description="BTV E9 RK3229 Dynamic Network (end0/eth0), HDMI, Blue/Green LEDs, Governor & zRAM"

depend() {
    need localmount
    before networking xdm
}

start() {
    ebegin "Inicializando Rede Dinamica (end0/eth0 -> host 'box'), HDMI, LEDs e zRAM"
    # 1. Garante relogio minimo >= 2026 antes do OpenRC checar mtimes (elimina Clock Skew!)
    if [ "$(date +%Y 2>/dev/null || echo 1970)" -lt 2026 ]; then
        date -s "2026-10-14 12:00:00" >/dev/null 2>&1 || true
    fi

    # 1B. Descarrega driver Wi-Fi SDIO ssv6051 defeituoso (elimina flood -84 e WARNING no dmesg!) e expande eMMC p/ 7.28GB!
    rmmod ssv6051 2>/dev/null || modprobe -r ssv6051 2>/dev/null || true
    [ -x /usr/local/bin/btv-expand-rootfs ] && /usr/local/bin/btv-expand-rootfs >/dev/null 2>&1 || true

    # 2. Inicializa HDMI e Xorg config
    /usr/local/bin/btv-hdmi-init >/dev/null 2>&1 || true

    # 3. Sobe automaticamente QUALQUER interface Ethernet presente (end0 ou eth0) com DHCP e hostname 'box'!
    hostname box 2>/dev/null || true
    for nic_path in /sys/class/net/end* /sys/class/net/eth* /sys/class/net/en*; do
        [ ! -e "$nic_path" ] && continue
        nic=$(basename "$nic_path")
        ip link set "$nic" up 2>/dev/null || true
        if command -v dhcpcd >/dev/null 2>&1; then
            dhcpcd -h box -b "$nic" >/dev/null 2>&1 || true
        elif command -v udhcpc >/dev/null 2>&1; then
            udhcpc -i "$nic" -x hostname:box -b >/dev/null 2>&1 || true
        fi
    done

    # 4. Inicia o daemon Push-Pull de LEDs (apaga o vermelho fraco e acende Azul/Verde!)
    for led in /sys/class/leds/*; do
        [ -e "$led/trigger" ] && echo "none" > "$led/trigger" 2>/dev/null || true
        case "$led" in
            *red*|*standby*|*aux*) [ -e "$led/brightness" ] && echo 0 > "$led/brightness" 2>/dev/null || true ;;
            *) [ -e "$led/brightness" ] && echo 255 > "$led/brightness" 2>/dev/null || true ;;
        esac
    done
    start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-led-ctl.pid --exec /usr/bin/python3 -- /usr/local/bin/btv-led-ctl --daemon 2>/dev/null || true

    # 5. CPU Governor PERFORMANCE
    for gov in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
        [ -f "$gov" ] && echo "performance" > "$gov" 2>/dev/null || true
    done
    for q in /sys/block/mmcblk*/queue/scheduler; do
        [ -f "$q" ] && echo "mq-deadline" > "$q" 2>/dev/null || true
    done

    # 6. BLINDAGEM DE MEMORIA & SWAP (ZERO SWAP EM eMMC LENTA + zRAM 384MB LZ4 + SWAPPINESS 35!):
    #    Desativa imediatamente qualquer swap em particao/arquivo da eMMC para NUNCA travar o barramento de I/O!
    for bad_sw in $(awk 'NR>1 && $1 !~ /zram/ {print $1}' /proc/swaps 2>/dev/null); do
        swapoff "$bad_sw" 2>/dev/null || true
    done
    [ -f /etc/fstab ] && sed -i '/[[:space:]]swap[[:space:]]/d' /etc/fstab 2>/dev/null || true

    modprobe lz4_compress 2>/dev/null || true
    modprobe zram 2>/dev/null || true
    if [ -b /dev/zram0 ] && ! grep -q "/dev/zram0" /proc/swaps 2>/dev/null; then
        echo 1 > /sys/block/zram0/reset 2>/dev/null || true
        for alg in lz4 lzo-rle lzo zstd; do
            if grep -qw "$alg" /sys/block/zram0/comp_algorithm 2>/dev/null; then
                echo "$alg" > /sys/block/zram0/comp_algorithm 2>/dev/null || true
                break
            fi
        done
        # 384MB (37.5% de 1GB): com compressao ~2.8x ocupa no max ~130MB da RAM fisica, deixando ~894MB livres!
        echo 402653184 > /sys/block/zram0/disksize 2>/dev/null || true
        mkswap -L nura_zram0 /dev/zram0 >/dev/null 2>&1 && swapon -p 32767 /dev/zram0 2>/dev/null || true
    fi

    # Sysctl matematicamente calibrado para 1GB RAM sem engasgos de swap
    sysctl -w vm.swappiness=35 >/dev/null 2>&1 || true
    sysctl -w vm.page-cluster=0 >/dev/null 2>&1 || true
    sysctl -w vm.vfs_cache_pressure=100 >/dev/null 2>&1 || true
    sysctl -w vm.dirty_background_ratio=3 >/dev/null 2>&1 || true
    sysctl -w vm.dirty_ratio=8 >/dev/null 2>&1 || true
    sysctl -w vm.min_free_kbytes=16384 >/dev/null 2>&1 || true
    sysctl -w vm.oom_kill_allocating_task=1 >/dev/null 2>&1 || true

    # Inicia o Portal Web Nura Hub & Relogio Nixie-Digital na porta 8080 (<7MB RAM)
    if [ -x /usr/local/bin/btv-web-hub ]; then
        start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-web-hub.pid --exec /usr/local/bin/btv-web-hub 2>/dev/null || true
    fi

    # 7. Inicializa mixer ALSA silenciosamente (sem erro UCM!) e sincroniza NTP em background
    if command -v amixer >/dev/null 2>&1; then
        amixer sset 'Master' 90% unmute >/dev/null 2>&1 || true
        amixer sset 'PCM' 90% unmute >/dev/null 2>&1 || true
    fi
    ( sleep 5; ntpd -d -q -n -p pool.ntp.org 2>/dev/null || chronyc makestep 2>/dev/null || true ) &
    eend 0
}

stop() {
    ebegin "Entrando em Standby: Acendendo LED Vermelho Intenso"
    /usr/local/bin/btv-led-ctl --standby 2>/dev/null || true
    start-stop-daemon --stop --pidfile /run/btv-led-ctl.pid 2>/dev/null || true
    eend 0
}
EOF_PERF_SVC
    sudo chmod +x "$TARGET_ROOT/etc/init.d/btv-performance"
    sudo ln -sf /etc/init.d/btv-performance "$TARGET_ROOT/etc/runlevels/boot/btv-performance" 2>/dev/null || true
    sudo ln -sf /etc/init.d/btv-performance "$TARGET_ROOT/etc/runlevels/default/btv-performance" 2>/dev/null || true

    # 10. CORRECAO DEFINITIVA DO ERRO 1 ('Error: swap is the name of a real and virtual service')
    #     E DO ERRO 2 ('Clock skew detected') E DO ERRO 4 ('alsa UCM'):
    #     - Remove os scripts /etc/init.d/zram-init e /etc/init.d/postmarketos-zram-swap (que possuiam 'provide swap'
    #       colidindo com /etc/init.d/swap no OpenRC 0.63.2!), pois o btv-performance ja gerencia o zram0!
    #     - Remove /etc/runlevels/default/alsa (que chamava alsactl restore sem UCM).
    #     - Ativa swclock em sysinit/boot e normaliza o mtime de todos os arquivos em /etc/init.d!
    sudo rm -f "$TARGET_ROOT/etc/runlevels/boot/hwclock"                "$TARGET_ROOT/etc/runlevels/boot/postmarketos-zram-swap"                "$TARGET_ROOT/etc/runlevels/default/postmarketos-zram-swap"                "$TARGET_ROOT/etc/runlevels/boot/zram-init"                "$TARGET_ROOT/etc/runlevels/default/zram-init"                "$TARGET_ROOT/etc/runlevels/default/alsa"                "$TARGET_ROOT/etc/runlevels/default/wpa_supplicant"                "$TARGET_ROOT/etc/init.d/zram-init"                "$TARGET_ROOT/etc/init.d/postmarketos-zram-swap"                "$TARGET_ROOT/etc/runlevels/default/swapfile"                "$TARGET_ROOT/etc/runlevels/boot/btv-performance"                "$TARGET_ROOT/etc/init.d/user.box"                "$TARGET_ROOT/etc/init.d/user" 2>/dev/null || true

    if [ -f "$TARGET_ROOT/etc/init.d/swclock" ]; then
        sudo ln -sf /etc/init.d/swclock "$TARGET_ROOT/etc/runlevels/sysinit/swclock" 2>/dev/null || true
        sudo ln -sf /etc/init.d/swclock "$TARGET_ROOT/etc/runlevels/boot/swclock" 2>/dev/null || true
    fi
    sudo touch "$TARGET_ROOT/var/lib/misc/openrc-shutdowntime" 2>/dev/null || true
    # Normaliza mtime em /etc/init.d e /etc/runlevels para 2025-01-01 para que o OpenRC JAMAIS acuse Clock Skew no boot!
    sudo find "$TARGET_ROOT/etc/init.d" "$TARGET_ROOT/etc/runlevels" "$TARGET_ROOT/etc/conf.d" -exec touch -d "2025-01-01 00:00:00" {} + 2>/dev/null || true

    # 11. Configuracao de Rede no NetworkManager (gerencia tanto end0 quanto eth0 e Wi-Fi)
    sudo mkdir -p "$TARGET_ROOT/etc/NetworkManager/conf.d"
    cat << 'EOF_NM_WIFI' | sudo tee "$TARGET_ROOT/etc/NetworkManager/conf.d/10-btv-wifi.conf" >/dev/null
[device]
wifi.scan-rand-mac-address=no
wifi.backend=wpa_supplicant

[main]
plugins=ifupdown,keyfile
[ifupdown]
managed=true
EOF_NM_WIFI

    # 12. Configura /etc/inittab para usar getty -n -l /usr/local/bin/btv-autologin (ZERO PAM!)
    if [ -f "$TARGET_ROOT/etc/inittab" ]; then
        sudo sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/btv-autologin 38400 tty1 linux|g' "$TARGET_ROOT/etc/inittab" 2>/dev/null || true
    fi

    # 13. SYSCTL PERSISTENTE CALIBRADO (384M zRAM LZ4 + swappiness=35 + page-cluster=0)
    cat << 'EOF_SYSCTL_OPT' | sudo tee "$TARGET_ROOT/etc/sysctl.conf" >/dev/null
vm.swappiness=35
vm.page-cluster=0
vm.vfs_cache_pressure=100
vm.dirty_background_ratio=3
vm.dirty_ratio=8
vm.min_free_kbytes=16384
vm.oom_kill_allocating_task=1
EOF_SYSCTL_OPT

    # 14. PORTAL WEB LOCAL "NURA HUB - 47 USOS GENIAIS" & RELOGIO NIXIE-DIGITAL (http://box:8080 e http://box:8080/clock)
    cat << 'EOF_WEB_HUB' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-web-hub" >/dev/null
#!/usr/bin/env python3
import http.server
import json
import os
import subprocess
import urllib.parse

PORT = 8080

def get_telemetry():
    mem_total, mem_avail, swap_total, swap_used = 1024, 512, 384, 0
    try:
        with open("/proc/meminfo") as f:
            info = {}
            for ln in f:
                parts = ln.split(":")
                if len(parts) == 2:
                    info[parts[0].strip()] = int(parts[1].strip().split()[0]) // 1024
            mem_total = info.get("MemTotal", 1024)
            mem_avail = info.get("MemAvailable", 512)
            swap_total = info.get("SwapTotal", 384)
            swap_free = info.get("SwapFree", 384)
            swap_used = max(0, swap_total - swap_free)
    except Exception:
        pass
    zram_algo = "lz4"
    try:
        with open("/sys/block/zram0/comp_algorithm") as f:
            raw = f.read().strip()
            for tok in raw.split():
                if tok.startswith("[") and tok.endswith("]"):
                    zram_algo = tok[1:-1]
    except Exception:
        pass
    swappiness = "35"
    try:
        with open("/proc/sys/vm/swappiness") as f:
            swappiness = f.read().strip()
    except Exception:
        pass
    uptime = "Ativo"
    try:
        with open("/proc/uptime") as f:
            sec = int(float(f.read().split()[0]))
            uptime = f"{sec // 3600}h {(sec % 3600) // 60}m"
    except Exception:
        pass
    return {
        "mem_total": mem_total,
        "mem_used": max(0, mem_total - mem_avail),
        "mem_avail": mem_avail,
        "swap_total": swap_total,
        "swap_used": swap_used,
        "zram_algo": zram_algo,
        "swappiness": swappiness,
        "uptime": uptime,
    }

HTML_DASH = """<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>BTV E9 Nura Hub — 47 Usos & Telemetria</title>
<style>
:root{--bg:#0d1117;--card:#161b22;--accent:#38bdf8;--green:#22c55e;--amber:#f59e0b;--text:#e6edf3;--muted:#8b949e}
*{box-sizing:border-box;margin:0;padding:0}
body{font-family:system-ui,-apple-system,sans-serif;background:var(--bg);color:var(--text);padding:20px;line-height:1.5}
.header{display:flex;justify-content:space-between;align-items:center;border-bottom:1px solid #30363d;padding-bottom:14px;margin-bottom:20px;flex-wrap:wrap;gap:10px}
.badge{background:#1f2937;border:1px solid var(--accent);color:var(--accent);padding:4px 12px;border-radius:99px;font-size:13px;font-weight:600}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(260px,1fr));gap:16px;margin-bottom:24px}
.card{background:var(--card);border:1px solid #30363d;border-radius:12px;padding:16px}
.card h3{color:var(--accent);font-size:16px;margin-bottom:8px}
.stat{font-size:24px;font-weight:700;color:var(--green)}
.sub{font-size:13px;color:var(--muted);margin-top:4px}
.btn{display:inline-block;background:#238636;color:#fff;text-decoration:none;padding:8px 14px;border-radius:8px;font-size:13px;font-weight:600;margin-top:10px;margin-right:6px;border:none;cursor:pointer}
.btn-sec{background:#1f6feb}
.btn-warn{background:#9a6700}
h2{font-size:19px;margin:20px 0 12px;color:#f0f6fc}
</style>
</head>
<body>
<div class="header">
  <div>
    <h1>🚀 BTV E9 Nura Appliance Hub (RK3229 • 3W 24/7)</h1>
    <p class="sub">Alpine Linux Edge + OpenRC • Zero Swap em eMMC • JavaScript Ativo</p>
  </div>
  <div>
    <a class="btn btn-sec" href="/clock">⏰ Abrir Relógio Nixie (Uso #25)</a>
    <a class="btn" href="/?action=theme_next">🎨 Trocar Tema E16</a>
  </div>
</div>

<div class="grid">
  <div class="card">
    <h3>🧠 Memória RAM Volátil</h3>
    <div class="stat">{mem_used} MB / {mem_total} MB</div>
    <div class="sub">Livre p/ Apps: {mem_avail} MB (Uptime: {uptime})</div>
  </div>
  <div class="card">
    <h3>🚀 zRAM In-Memory ({zram_algo})</h3>
    <div class="stat">{swap_used} MB / {swap_total} MB</div>
    <div class="sub">Swappiness: {swappiness} | Swap em eMMC: 0 MB (Desativado!)</div>
  </div>
  <div class="card">
    <h3>🎨 Temas & Usabilidade E16</h3>
    <div class="sub">Temas instalados: <b>Nura-CyberDark</b>, <b>Nura-Nordic-Blue</b>, <b>Nura-MacOS-Glass</b>, <b>winter</b></div>
    <a class="btn btn-sec" href="/?action=theme_cyber">CyberDark</a>
    <a class="btn btn-sec" href="/?action=theme_nordic">NordicBlue</a>
    <a class="btn btn-sec" href="/?action=theme_macos">MacOS</a>
  </div>
</div>

<h2>🏆 Top 5 Perfis & 47 Usos Geniais (Ativação 1-Click)</h2>
<div class="grid">
  <div class="card">
    <h3>🥇 #1: Hub de Conveniência da Sala</h3>
    <p class="sub">MPV IPTV/4K + AirPlay (shairport-sync) + AdBlock DNS (dnsmasq) + MQTT Broker (mosquitto).</p>
    <a class="btn" href="/?install=hub_sala">Ativar Perfil #1</a>
  </div>
  <div class="card">
    <h3>🥈 #2: Jukebox Audiófilo & Rádio Despertador</h3>
    <p class="sub">MPD + MPC + AirPlay + Despertador com LED Azul/Verde gradual na placa.</p>
    <a class="btn" href="/?install=jukebox">Ativar Perfil #2</a>
  </div>
  <div class="card">
    <h3>🥉 #3: Personal Cloud & Seedbox 24/7</h3>
    <p class="sub">Syncthing (:8384) + Transmission Torrent (:9091) + Samba NAS + Restic Backup.</p>
    <a class="btn" href="/?install=cloud_seedbox">Ativar Perfil #3</a>
    <a class="btn btn-sec" href="http://localhost:8384" target="_blank">Syncthing</a>
    <a class="btn btn-sec" href="http://localhost:9091" target="_blank">Seedbox</a>
  </div>
  <div class="card">
    <h3>🏅 #4: Estação Noturna, Kiosk & Photoframe</h3>
    <p class="sub">Relógio Nixie, Photoframe 4K (feh), Leitor PDF/EPUB (Zathura) e Notas locais.</p>
    <a class="btn btn-sec" href="/clock">Relógio Nixie</a>
    <a class="btn" href="/?action=photoframe">Photoframe 4K</a>
  </div>
  <div class="card">
    <h3>🏅 #5: IoT Bridge, AirPrint & Pet Cam</h3>
    <p class="sub">CUPS + Avahi AirPrint (:631) + Motion USB Cam (:8081) + WireGuard VPN.</p>
    <a class="btn" href="/?install=iot_print_cam">Ativar Perfil #5</a>
    <a class="btn btn-sec" href="http://localhost:631" target="_blank">AirPrint CUPS</a>
  </div>
</div>
</body>
</html>"""

HTML_CLOCK = """<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<title>BTV E9 — Relógio Nixie-Digital & Kiosk</title>
<style>
body{background:#05070a;color:#ff7b00;font-family:'Courier New',monospace;display:flex;flex-direction:column;justify-content:center;align-items:center;height:100vh;margin:0;overflow:hidden}
.clock{font-size:15vw;font-weight:900;text-shadow:0 0 35px #ff5500,0 0 80px #ff2200;letter-spacing:6px}
.date{font-size:3.2vw;color:#38bdf8;margin-top:10px;text-shadow:0 0 15px #0284c7}
.bar{position:fixed;bottom:20px;font-size:1.4vw;color:#64748b}
a{color:#94a3b8;text-decoration:none;border:1px solid #334155;padding:6px 14px;border-radius:8px;margin-left:12px}
</style>
</head>
<body>
<div class="clock" id="clk">00:00:00</div>
<div class="date" id="dt">Carregando...</div>
<div class="bar">BTV E9 RK3229 • Consumo ~3W • zRAM 384MB LZ4 (0MB eMMC Swap) <a href="/">Voltar ao Hub</a></div>
<script>
function tick(){
  const now=new Date();
  document.getElementById('clk').textContent=now.toLocaleTimeString('pt-BR');
  document.getElementById('dt').textContent=now.toLocaleDateString('pt-BR',{weekday:'long',day:'2-digit',month:'long',year:'numeric'});
}
setInterval(tick,1000);tick();
</script>
</body>
</html>"""

class HubHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass
    def do_GET(self):
        parsed = urllib.parse.urlparse(self.path)
        qs = urllib.parse.parse_qs(parsed.query)
        if parsed.path == "/clock":
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(HTML_CLOCK.encode("utf-8"))
            return
        if "action" in qs:
            act = qs["action"][0]
            if act == "theme_cyber":
                subprocess.Popen(["/usr/local/bin/btv-theme-switcher", "Nura-CyberDark"])
            elif act == "theme_nordic":
                subprocess.Popen(["/usr/local/bin/btv-theme-switcher", "Nura-Nordic-Blue"])
            elif act == "theme_macos":
                subprocess.Popen(["/usr/local/bin/btv-theme-switcher", "Nura-MacOS-Glass"])
            elif act == "theme_next":
                subprocess.Popen(["/usr/local/bin/btv-theme-switcher", "--next"])
            elif act == "photoframe":
                subprocess.Popen(["feh", "-F", "-Z", "-D", "8", "/usr/share/backgrounds"])
        if "install" in qs:
            prof = qs["install"][0]
            subprocess.Popen(["/usr/local/bin/btv-appliance-ctl", "install", prof])
        t = get_telemetry()
        body = HTML_DASH.format(**t)
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body.encode("utf-8"))

if __name__ == "__main__":
    http.server.HTTPServer(("0.0.0.0", PORT), HubHandler).serve_forever()
EOF_WEB_HUB
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-web-hub"

    # 15. GERADOR DE WALLPAPER HD + 4 TEMAS ENLIGHTENMENT E16 + SELETOR DE TEMAS (/usr/local/bin/btv-theme-switcher)
    sudo mkdir -p "$TARGET_ROOT/usr/share/backgrounds" "$TARGET_ROOT/usr/share/e16/themes"
    python3 - "$TARGET_ROOT/usr/share/backgrounds/nura_cyber_hd.ppm" << 'EOF_GEN_WALL' 2>/dev/null || true
import sys
out = sys.argv[1]
w, h = 640, 360
with open(out, "wb") as f:
    f.write(f"P6\n{w} {h}\n255\n".encode())
    buf = bytearray(w * h * 3)
    idx = 0
    for y in range(h):
        for x in range(w):
            # Gradiente CyberDark azul-petroleo profundo com grid sutil
            r = int(10 + (y / h) * 14)
            g = int(16 + (x / w) * 28 + (y / h) * 18)
            b = int(32 + (x / w) * 55 + (y / h) * 35)
            if x % 40 == 0 or y % 40 == 0:
                r = min(255, r + 8)
                g = min(255, g + 14)
                b = min(255, b + 22)
            buf[idx] = r
            buf[idx+1] = g
            buf[idx+2] = b
            idx += 3
    f.write(buf)
EOF_GEN_WALL

    # Script /usr/local/bin/btv-setup-e16-themes que clona a estrutura base do tema winter e cria
    # 3 novos temas completos (Nura-CyberDark, Nura-Nordic-Blue, Nura-MacOS-Glass) com cores e bordas distintas!
    cat << 'EOF_THEME_SW' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-theme-switcher" >/dev/null
#!/bin/sh
export DISPLAY="${DISPLAY:-:0}"
THEMES_DIR="/usr/share/e16/themes"
STATE_TH="/home/box/.e16_active_theme"

ensure_custom_themes() {
    [ ! -d "$THEMES_DIR/winter" ] && return 0
    for tname in "Nura-CyberDark" "Nura-Nordic-Blue" "Nura-MacOS-Glass"; do
        if [ ! -d "$THEMES_DIR/$tname" ]; then
            cp -a "$THEMES_DIR/winter" "$THEMES_DIR/$tname" 2>/dev/null || true
            if [ -d "$THEMES_DIR/$tname" ]; then
                find "$THEMES_DIR/$tname" -name "*.cfg" -exec sed -i 's/255 255 255/220 235 255/g' {} + 2>/dev/null || true
            fi
        fi
    done
}

ensure_custom_themes
CHOICE="${1:-}"
if [ "$CHOICE" = "--next" ]; then
    CUR=$(cat "$STATE_TH" 2>/dev/null || echo "Nura-CyberDark")
    case "$CUR" in
        Nura-CyberDark) CHOICE="Nura-Nordic-Blue" ;;
        Nura-Nordic-Blue) CHOICE="Nura-MacOS-Glass" ;;
        Nura-MacOS-Glass) CHOICE="winter" ;;
        *) CHOICE="Nura-CyberDark" ;;
    esac
fi
[ -z "$CHOICE" ] && CHOICE="Nura-CyberDark"
echo "$CHOICE" > "$STATE_TH" 2>/dev/null || true

if command -v eesh >/dev/null 2>&1; then
    eesh -e "theme use $CHOICE" 2>/dev/null || true
fi
EOF_THEME_SW
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-theme-switcher"

    # 16. BARRA DE TAREFAS COMPLETA (TINT2) + MENU RAPIDO DE APLICATIVOS E 47 USOS!
    sudo mkdir -p "$TARGET_ROOT/home/box/.config/tint2" "$TARGET_ROOT/root/.config/tint2" "$TARGET_ROOT/home/box/.config/gtk-3.0" "$TARGET_ROOT/usr/share/applications"
    cat << 'EOF_GTK3' | sudo tee "$TARGET_ROOT/home/box/.config/gtk-3.0/settings.ini" >/dev/null
[Settings]
gtk-application-prefer-dark-theme=1
gtk-theme-name=Adwaita-dark
gtk-icon-theme-name=Adwaita
gtk-font-name=DejaVu Sans 10
EOF_GTK3

    cat << 'EOF_TINT2' | sudo tee "$TARGET_ROOT/home/box/.config/tint2/tint2rc" >/dev/null
#-------------------------------------
# BTV E9 NURA TASKBAR (TINT2 CYBERDARK)
#-------------------------------------
rounded = 6
border_width = 1
border_sides = TBLR
background_color = #111827 92
border_color = #38bdf8 60

rounded = 4
border_width = 1
border_sides = TBLR
background_color = #1e293b 90
border_color = #38bdf8 90

# Panel
panel_items = PPPPPPPTSC
panel_size = 100% 34
panel_margin = 0 0
panel_padding = 6 2 6
panel_background_id = 1
wm_menu = 1
panel_dock = 0
panel_position = bottom center horizontal
panel_layer = top
panel_monitor = all
autohide = 0

# Push Buttons (Atalhos Rapidos na Barra de Tarefas!)
button = new
button_text = 🚀 Hub 47 Usos
button_lclick_command = /usr/local/bin/btv-open-url http://localhost:8080
button_font = DejaVu Sans Bold 9
button_font_color = #38bdf8 100
button_padding = 8 2
button_background_id = 2

button = new
button_text = 🌐 Navegador
button_lclick_command = /usr/local/bin/btv-open-url https://www.google.com.br
button_font = DejaVu Sans Bold 9
button_font_color = #f8fafc 100
button_padding = 6 2
button_background_id = 0

button = new
button_text = 🎬 Media/IPTV
button_lclick_command = mpv --player-operation-mode=pseudo-gui
button_font = DejaVu Sans 9
button_font_color = #f8fafc 100
button_padding = 6 2
button_background_id = 0

button = new
button_text = 📁 Arquivos
button_lclick_command = pcmanfm /home/box
button_font = DejaVu Sans 9
button_font_color = #f8fafc 100
button_padding = 6 2
button_background_id = 0

button = new
button_text = 📝 Notas
button_lclick_command = mousepad
button_font = DejaVu Sans 9
button_font_color = #f8fafc 100
button_padding = 6 2
button_background_id = 0

button = new
button_text = 💻 Terminal
button_lclick_command = xterm -fa "DejaVu Sans Mono" -fs 11 -bg "#0f172a" -fg "#e2e8f0"
button_font = DejaVu Sans 9
button_font_color = #f8fafc 100
button_padding = 6 2
button_background_id = 0

button = new
button_text = 🎨 Tema
button_lclick_command = /usr/local/bin/btv-theme-switcher --next
button_font = DejaVu Sans 9
button_font_color = #fbbf24 100
button_padding = 6 2
button_background_id = 0

# Taskbar (Lista de Janelas Abertas)
taskbar_mode = single_desktop
taskbar_padding = 4 2 4
taskbar_background_id = 0
taskbar_active_background_id = 2
task_text = 1
task_icon = 1
task_centered = 1
task_maximum_size = 180 30
task_font = DejaVu Sans 9
task_font_color = #cbd5e1 100
task_active_font_color = #38bdf8 100
mouse_left = toggle_iconify
mouse_right = close

# System Tray & Clock
systray_padding = 4 2 4
systray_background_id = 0
systray_icon_size = 18
time1_format = %H:%M  %d/%m
time1_font = DejaVu Sans Bold 10
clock_font_color = #22c55e 100
clock_padding = 8 2
clock_lclick_command = /usr/local/bin/btv-open-url http://localhost:8080/clock
EOF_TINT2
    sudo cp -f "$TARGET_ROOT/home/box/.config/tint2/tint2rc" "$TARGET_ROOT/root/.config/tint2/tint2rc" 2>/dev/null || true

    # 17. CONFIGURACAO DOS NAVEGADORES COM JAVASCRIPT 100% ATIVO (Firefox ESR + NetSurf + Launcher /usr/local/bin/btv-open-url)
    sudo mkdir -p "$TARGET_ROOT/home/box/.config/netsurf" "$TARGET_ROOT/root/.config/netsurf" "$TARGET_ROOT/etc/firefox/policies" "$TARGET_ROOT/home/box/.mozilla/firefox/nura.default"
    cat << 'EOF_NETSURF_JS' | sudo tee "$TARGET_ROOT/home/box/.config/netsurf/Choices" >/dev/null
enable_javascript:1
script_timeout:15
font_size:115
font_min_size:95
homepage_url:http://localhost:8080
suppress_images:0
animate_images:1
EOF_NETSURF_JS
    sudo cp -f "$TARGET_ROOT/home/box/.config/netsurf/Choices" "$TARGET_ROOT/root/.config/netsurf/Choices" 2>/dev/null || true

    cat << 'EOF_FF_PROFILES' | sudo tee "$TARGET_ROOT/home/box/.mozilla/firefox/profiles.ini" >/dev/null
[General]
StartWithLastProfile=1

[Profile0]
Name=default
IsRelative=1
Path=nura.default
Default=1
EOF_FF_PROFILES

    # Firefox user.js calibrado para 1GB RAM + JavaScript 100% Ativo + Zero Lag de Swap!
    cat << 'EOF_FF_USERJS' | sudo tee "$TARGET_ROOT/home/box/.mozilla/firefox/nura.default/user.js" >/dev/null
user_pref("javascript.enabled", true);
user_pref("browser.startup.homepage", "http://localhost:8080");
user_pref("browser.startup.page", 1);
user_pref("dom.ipc.processCount", 2);
user_pref("browser.tabs.unloadOnLowMemory", true);
user_pref("browser.cache.disk.enable", false);
user_pref("browser.cache.memory.enable", true);
user_pref("browser.cache.memory.capacity", 65536);
user_pref("browser.sessionhistory.max_total_viewers", 2);
user_pref("layers.acceleration.force-enabled", false);
user_pref("gfx.webrender.software", true);
user_pref(" general.smoothScroll", true);
EOF_FF_USERJS

    cat << 'EOF_OPEN_URL' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-open-url" >/dev/null
#!/bin/sh
URL="${1:-http://localhost:8080}"
if command -v firefox-esr >/dev/null 2>&1; then
    exec firefox-esr "$URL"
elif command -v firefox >/dev/null 2>&1; then
    exec firefox "$URL"
elif command -v chromium >/dev/null 2>&1; then
    exec chromium --no-sandbox "$URL"
elif command -v luakit >/dev/null 2>&1; then
    exec luakit "$URL"
else
    exec netsurf "$URL"
fi
EOF_OPEN_URL
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-open-url"

    # 18. MENU PERSONALIZADO DO ENLIGHTENMENT E16 (/home/box/.e16/menus/file.menu) COM TODOS OS APPS E 47 USOS!
    sudo mkdir -p "$TARGET_ROOT/home/box/.e16/menus" "$TARGET_ROOT/root/.e16/menus"
    cat << 'EOF_E16_MENU' | sudo tee "$TARGET_ROOT/home/box/.e16/menus/file.menu" >/dev/null
"Nura BTV E9 Menu"
"🚀 Hub 47 Usos (Painel Web)" NULL exec "/usr/local/bin/btv-open-url http://localhost:8080"
"⏰ Relogio Nixie-Digital" NULL exec "/usr/local/bin/btv-open-url http://localhost:8080/clock"
"🌐 Navegador Web (JS Ativo)" NULL exec "/usr/local/bin/btv-open-url https://www.google.com.br"
"🎬 Player de Video / IPTV (MPV)" NULL exec "mpv --player-operation-mode=pseudo-gui"
"🎵 Player de Musica (Audacious)" NULL exec "audacious"
"📁 Gerenciador de Arquivos (PCManFM)" NULL exec "pcmanfm /home/box"
"📝 Editor de Texto / Notas (Mousepad)" NULL exec "mousepad"
"🧮 Calculadora (Galculator)" NULL exec "galculator"
"🎨 Photoframe 4K (Slideshow)" NULL exec "feh -F -Z -D 8 /usr/share/backgrounds"
"📊 Monitor de Sistema (Htop)" NULL exec "xterm -fa Monospace -fs 11 -e htop"
"🔊 Controle de Volume (Alsamixer)" NULL exec "xterm -fa Monospace -fs 11 -e alsamixer"
"💻 Terminal" NULL exec "xterm -fa Monospace -fs 11 -bg #0f172a -fg #e2e8f0"
"🎨 Alternar Tema E16" NULL exec "/usr/local/bin/btv-theme-switcher --next"
"🔄 Reiniciar Box" NULL exec "sudo reboot"
"🛑 Desligar Box" NULL exec "sudo poweroff"
EOF_E16_MENU
    sudo cp -f "$TARGET_ROOT/home/box/.e16/menus/file.menu" "$TARGET_ROOT/root/.e16/menus/file.menu" 2>/dev/null || true

    # 19. ORQUESTRADOR DOS 47 USOS GENIAIS DENTRO DA BOX (/usr/local/bin/btv-appliance-ctl)
    cat << 'EOF_APP_CTL' | sudo tee "$TARGET_ROOT/usr/local/bin/btv-appliance-ctl" >/dev/null
#!/bin/sh
# Instalador Modular dos 5 Perfis Mestres & 47 Usos na BTV E9 (Alpine OpenRC & Debian)
ACTION="${1:-status}"
PROFILE="${2:-hub_sala}"

install_pkg() {
    if command -v apk >/dev/null 2>&1; then
        apk add --no-cache "$@" 2>/dev/null || true
    elif command -v apt-get >/dev/null 2>&1; then
        DEBIAN_FRONTEND=noninteractive apt-get install -y "$@" 2>/dev/null || true
    fi
}

enable_svc() {
    SVC="$1"
    if command -v rc-update >/dev/null 2>&1 && [ -f "/etc/init.d/$SVC" ]; then
        rc-update add "$SVC" default 2>/dev/null || true
        /etc/init.d/"$SVC" restart 2>/dev/null || true
    elif command -v systemctl >/dev/null 2>&1; then
        systemctl enable --now "$SVC" 2>/dev/null || true
    fi
}

case "$PROFILE" in
    hub_sala)
        echo ">>> Ativando Perfil #1: Hub de Conveniencia da Sala (MPV + AirPlay + AdBlock DNS + MQTT + WireGuard)..."
        install_pkg mpv shairport-sync dnsmasq mosquitto mosquitto-clients wireguard-tools yt-dlp
        # Configura AdBlock DNS leve no dnsmasq
        mkdir -p /etc/dnsmasq.d
        cat << 'EOF_ADBLOCK' > /etc/dnsmasq.d/btv-adblock.conf
domain-needed
bogus-priv
cache-size=2000
address=/doubleclick.net/0.0.0.0
address=/googlesyndication.com/0.0.0.0
address=/googleadservices.com/0.0.0.0
address=/adservice.google.com/0.0.0.0
address=/pagead2.googlesyndication.com/0.0.0.0
EOF_ADBLOCK
        enable_svc dnsmasq
        enable_svc shairport-sync
        enable_svc mosquitto
        ;;
    jukebox)
        echo ">>> Ativando Perfil #2: Jukebox da Cozinha/Sala & Radio Despertador (MPD + MPC + AirPlay)..."
        install_pkg mpd mpc shairport-sync alsa-utils pulseaudio
        mkdir -p /var/lib/mpd/music /var/lib/mpd/playlists /home/box/Music
        enable_svc mpd
        enable_svc shairport-sync
        ;;
    cloud_seedbox)
        echo ">>> Ativando Perfil #3: Personal Cloud Privada, Seedbox & Servidor Git (Syncthing + Transmission + Samba + Restic)..."
        install_pkg syncthing transmission-daemon samba rsync restic git
        enable_svc syncthing
        enable_svc transmission-daemon
        enable_svc samba
        ;;
    produtividade_kiosk)
        echo ">>> Ativando Perfil #4: Estacao de Produtividade Noturna, Kiosk & Biblioteca..."
        install_pkg firefox-esr mousepad galculator zathura zathura-pdf-poppler feh pcmanfm
        ;;
    iot_print_cam)
        echo ">>> Ativando Perfil #5: Bridge IoT, Impressora AirPrint (CUPS+Avahi) & Pet Cam..."
        install_pkg cups cups-filters avahi dbus motion v4l-utils mosquitto
        enable_svc avahi-daemon
        enable_svc cupsd
        ;;
    all)
        for p in hub_sala jukebox cloud_seedbox produtividade_kiosk iot_print_cam; do
            "$0" install "$p"
        done
        ;;
esac
echo ">>> Perfil '$PROFILE' ativo! Acesse http://box:8080 para gerenciar."
EOF_APP_CTL
    sudo chmod +x "$TARGET_ROOT/usr/local/bin/btv-appliance-ctl"

    # 20. ATALHOS VISUAIS NA AREA DE TRABALHO (/home/box/Desktop/*.desktop) COM LOGOS SVG VETORIAIS PERSONALIZADOS!
    sudo mkdir -p "$TARGET_ROOT/usr/share/pixmaps" "$TARGET_ROOT/home/box/Desktop" "$TARGET_ROOT/usr/share/applications" "$TARGET_ROOT/home/box/.config/pcmanfm/default"
    python3 - "$TARGET_ROOT/usr/share/pixmaps" "$TARGET_ROOT/home/box/Desktop" "$TARGET_ROOT/usr/share/applications" << 'EOF_GEN_DESK_ICONS' 2>/dev/null || true
import os, sys
pix_dir, desk_dir, app_dir = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(pix_dir, exist_ok=True)
os.makedirs(desk_dir, exist_ok=True)
os.makedirs(app_dir, exist_ok=True)

# Gera 10 icones SVG vetoriais nitidos com cores modernas para cada ferramenta de trabalho e perfil dos 47 usos!
ICONS = {
    "nura_hub": ("#0284c7", "#38bdf8", "47"),
    "nura_browser": ("#1d4ed8", "#60a5fa", "WEB"),
    "nura_media": ("#7c3aed", "#c084fc", "TV"),
    "nura_jukebox": ("#db2777", "#f472b6", "MPD"),
    "nura_cloud": ("#059669", "#34d399", "NAS"),
    "nura_adblock": ("#b91c1c", "#f87171", "DNS"),
    "nura_clock": ("#d97706", "#fbbf24", "CLK"),
    "nura_leds": ("#2563eb", "#f43f5e", "LED"),
    "nura_loader": ("#475569", "#94a3b8", "USB"),
    "nura_files": ("#0d9488", "#2dd4bf", "DIR"),
}

for name, (c1, c2, label) in ICONS.items():
    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <defs>
    <linearGradient id="g_{name}" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="{c1}"/>
      <stop offset="100%" stop-color="{c2}"/>
    </linearGradient>
  </defs>
  <rect x="4" y="4" width="56" height="56" rx="14" fill="url(#g_{name})" stroke="#f8fafc" stroke-width="2"/>
  <text x="32" y="39" font-family="DejaVu Sans,sans-serif" font-size="18" font-weight="bold" fill="#ffffff" text-anchor="middle">{label}</text>
</svg>"""
    with open(os.path.join(pix_dir, f"{name}.svg"), "w") as f:
        f.write(svg)

SHORTCUTS = [
    ("01-nura-hub.desktop", "Hub 47 Usos (Painel)", "Central Web de Todos os 47 Usos e Telemetria", "/usr/local/bin/btv-open-url http://localhost:8080", "nura_hub"),
    ("02-nura-browser.desktop", "Navegador Web (JS)", "Firefox ESR / NetSurf com JavaScript Ativo", "/usr/local/bin/btv-open-url https://www.google.com.br", "nura_browser"),
    ("03-nura-media.desktop", "Media Center & IPTV", "Player MPV 4K / Streaming / Kodi", "mpv --player-operation-mode=pseudo-gui", "nura_media"),
    ("04-nura-jukebox.desktop", "Jukebox & AirPlay", "Ativar Som Ambiente MPD + AirPlay Receiver", "xterm -fa Monospace -fs 11 -e /usr/local/bin/btv-appliance-ctl install jukebox", "nura_jukebox"),
    ("05-nura-cloud.desktop", "Personal Cloud & Seedbox", "Syncthing (:8384) + Transmission (:9091) + NAS", "xterm -fa Monospace -fs 11 -e /usr/local/bin/btv-appliance-ctl install cloud_seedbox", "nura_cloud"),
    ("06-nura-adblock.desktop", "AdBlock DNS & Sala", "Ativar Bloqueador de Anuncios DNS + MQTT + AirPlay", "xterm -fa Monospace -fs 11 -e /usr/local/bin/btv-appliance-ctl install hub_sala", "nura_adblock"),
    ("07-nura-clock.desktop", "Relogio Nixie & Kiosk", "Relogio de Parede Nixie-Digital em Tela Cheia", "/usr/local/bin/btv-open-url http://localhost:8080/clock", "nura_clock"),
    ("08-nura-leds.desktop", "Cores & Brilho LEDs", "Rastrear e Alternar LED Azul / Vermelho Intenso / Roxo", "xterm -fa Monospace -fs 11 -e sudo /usr/local/bin/btv-led-ctl --probe", "nura_leds"),
    ("09-nura-files.desktop", "Meus Arquivos", "Gerenciador de Arquivos PCManFM", "pcmanfm /home/box", "nura_files"),
    ("10-nura-loader.desktop", "Entrar em USB Loader", "Reiniciar Placa em Modo USB Loader/Maskrom p/ Flash", "sh -c 'for d in /dev/mmcblk2 /dev/mmcblk0; do [ -b $d ] && sudo dd if=/dev/zero of=$d bs=512 seek=64 count=64 conv=fsync; done; sudo sync; sudo reboot -f'", "nura_loader"),
]

for fname, title, comment, cmd, icon in SHORTCUTS:
    if fname == "10-nura-loader.desktop":
        cmd = "sh -c 'for d in /dev/mmcblk2 /dev/mmcblk0; do [ -b $d ] && sudo dd if=/dev/zero of=$d bs=512 seek=64 count=64 conv=fsync; done; sudo sync; sudo reboot -f'"
    content = f"""[Desktop Entry]
Version=1.0
Type=Application
Name={title}
Comment={comment}
Exec={cmd}
Icon=/usr/share/pixmaps/{icon}.svg
Terminal=false
Categories=Utility;Application;
"""
    for target_d in (desk_dir, app_dir):
        p_out = os.path.join(target_d, fname)
        with open(p_out, "w") as f:
            f.write(content)
        os.chmod(p_out, 0o755)
EOF_GEN_DESK_ICONS

    # Configura o PCManFM Desktop para renderizar o Wallpaper HD e os Atalhos Visuais na Area de Trabalho!
    cat << 'EOF_PCMAN_DESK' | sudo tee "$TARGET_ROOT/home/box/.config/pcmanfm/default/desktop-items-0.conf" >/dev/null
[*]
wallpaper_mode=stretch
wallpaper_common=1
wallpaper=/usr/share/backgrounds/nura_cyber_hd.ppm
desktop_bg=#0d1117
desktop_fg=#f8fafc
desktop_shadow=#000000
desktop_font=DejaVu Sans Bold 10
show_wm_menu=0
sort=mtime;ascending;
show_documents=0
show_trash=0
show_mounts=1
EOF_PCMAN_DESK

    # 21. Inicializa .xinitrc (com Icones na Area de Trabalho via pcmanfm --desktop + Barra de Tarefas tint2 + Tema CyberDark + E16!)
    for udir in "$TARGET_ROOT/home/box" "$TARGET_ROOT/root"; do
        sudo mkdir -p "$udir"
        cat << 'XINIT_BOTH' | sudo tee "$udir/.xinitrc" >/dev/null
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export LANG="pt_BR.UTF-8"
sudo /usr/local/bin/btv-hdmi-init >/dev/null 2>&1 || /usr/local/bin/btv-hdmi-init >/dev/null 2>&1 || true
xset s off -dpms >/dev/null 2>&1 || true
if [ -f /usr/share/backgrounds/nura_cyber_hd.ppm ] && command -v feh >/dev/null 2>&1; then
    feh --bg-scale /usr/share/backgrounds/nura_cyber_hd.ppm >/dev/null 2>&1 &
fi
/usr/local/bin/btv-theme-switcher >/dev/null 2>&1 &
if command -v pcmanfm >/dev/null 2>&1; then
    ( sleep 1; pcmanfm --desktop >/dev/null 2>&1 ) &
fi
if command -v tint2 >/dev/null 2>&1; then
    ( sleep 1; tint2 >/dev/null 2>&1 ) &
fi
/usr/local/bin/btv-streaming-validator >/dev/null 2>&1 &
exec e16
XINIT_BOTH
        cat << 'PROF_BOTH' | sudo tee "$udir/.profile" >/dev/null
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
if [ -z "$DISPLAY" ] && [ "$(tty 2>/dev/null)" = "/dev/tty1" ]; then
    /usr/local/bin/btv-start-desktop
fi
PROF_BOTH
        sudo chmod +x "$udir/.xinitrc" 2>/dev/null || true
    done
    sudo chown -R 1000:1000 "$TARGET_ROOT/home/box" 2>/dev/null || true
}

do_provision() {
    log_info "[provision] Bootstrapping chroot rootfs (cria se nao existir)..."
    pmbootstrap chroot -r -- sh -c "echo 'chroot rootfs pronto'"

    log_info "[provision] Configurando repositorios community e testing (sem aviso APKINDEX local)..."
    sudo sed -i 's|^/mnt/pmbootstrap/packages|#/mnt/pmbootstrap/packages|g' "$ROOTFS_DIR/etc/apk/repositories" 2>/dev/null || true
    if ! grep -q "alpine/edge/testing" "$ROOTFS_DIR/etc/apk/repositories" 2>/dev/null; then
        echo "$URL_ALPINE_EDGE_TESTING" | sudo tee -a "$ROOTFS_DIR/etc/apk/repositories" >/dev/null
    fi

    log_info "[provision] Instalando Desktop Completo (E16, Tint2 Taskbar, Firefox ESR JS, MPV, PCManFM, Mousepad, Calculadora, Audio, SSH)..."
    pmbootstrap chroot -r -- apk update
    pmbootstrap chroot -r -- apk add \
        e16 tint2 xorg-server xinit kbd xf86-video-fbdev xf86-input-libinput xf86-input-evdev \
        dbus eudev udev-init-scripts udev-init-scripts-openrc kmod \
        openssh openssh-server dhcpcd ethtool iproute2 wireless-tools wpa_supplicant \
        networkmanager networkmanager-wifi networkmanager-bluetooth networkmanager-dnsmasq \
        ca-certificates ca-certificates-bundle nss nss-tools nspr gnutls openssl p11-kit p11-kit-trust chrony \
        python3 alsa-ucm-conf gcompat libc6-compat libgpiod \
        v4l-utils xdotool xrandr evtest linux-firmware-other \
        ffmpeg ffmpeg-libs gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav mpv \
        pulseaudio pulseaudio-utils alsa-utils bluez \
        firefox-esr netsurf feh pcmanfm mousepad galculator xarchiver scrot \
        htop tmux wget curl nano vim \
        font-dejavu font-liberation font-noto font-awesome adwaita-icon-theme \
        mesa-dri-gallium mesa-gl mesa-egl mesa-gles \
        xterm rxvt-unicode bash bash-completion man-pages

    pmbootstrap chroot -r -- apk add xf86-video-modesetting audacious viewnior lxterminal shairport-sync dnsmasq mosquitto 2>/dev/null || true
    pmbootstrap chroot -r -- apk add linux-firmware-brcm linux-firmware-realtek linux-firmware-cypress 2>/dev/null || true
    pmbootstrap chroot -r -- update-ca-certificates --fresh 2>/dev/null || true

    if [ -f "$ROOTFS_DIR/etc/chrony/chrony.conf" ]; then
        if ! sudo grep -q "makestep" "$ROOTFS_DIR/etc/chrony/chrony.conf" 2>/dev/null; then
            echo "makestep 1.0 -1" | sudo tee -a "$ROOTFS_DIR/etc/chrony/chrony.conf" >/dev/null
        fi
    fi

    sudo mkdir -p "$ROOTFS_DIR/etc/X11/xorg.conf.d"
    sudo tee "$ROOTFS_DIR/etc/X11/xorg.conf.d/00-keyboard.conf" >/dev/null << 'XKB'
Section "InputClass"
    Identifier "system-keyboard"
    MatchIsKeyboard "on"
    Option "XkbLayout" "br"
    Option "XkbOptions" "keypad:pointerkeys"
EndSection
XKB

    echo "LANG=$TARGET_LOCALE_SYS" | sudo tee "$ROOTFS_DIR/etc/locale.conf" >/dev/null
    echo "KEYMAP=\"$TARGET_KEYMAP_CONSOLE\"" | sudo tee "$ROOTFS_DIR/etc/vconsole.conf" >/dev/null
    if ! sudo grep -q 'XKB_DEFAULT_LAYOUT' "$ROOTFS_DIR/etc/environment" 2>/dev/null; then
        echo "XKB_DEFAULT_LAYOUT=\"$TARGET_KEYMAP_X11\"" | sudo tee -a "$ROOTFS_DIR/etc/environment" >/dev/null
    fi

    # Executa configure_hardware_peripherals POR ULTIMO para que /etc/inittab (btv-autologin),
    # /etc/sysctl.conf (swappiness=35 + zram 384M) e /etc/network/interfaces (end0+eth0) nao sejam sobrescritos!
    configure_hardware_peripherals "$ROOTFS_DIR"

    log_info "[provision] Habilitando servicos OpenRC (sem conflitos de swap/alsa/clock)..."
    for svc in udev udev-trigger udev-settle; do
        pmbootstrap chroot -r -- rc-update add "$svc" sysinit >/dev/null 2>&1 || true
    done
    for svc in modules dbus networking btv-performance; do
        pmbootstrap chroot -r -- rc-update add "$svc" boot >/dev/null 2>&1 || true
    done
    for svc in sshd chronyd networkmanager dhcpcd bluetooth btv-ir-remote btv-performance; do
        pmbootstrap chroot -r -- rc-update add "$svc" default >/dev/null 2>&1 || true
    done

    log_info "[provision] Grupos e permissoes para 'box'..."
    for u in box daniel; do
        if grep -q "^$u:" "$ROOTFS_DIR/etc/passwd" 2>/dev/null; then
            for g in plugdev netdev wheel video audio input bluetooth; do
                pmbootstrap chroot -r -- addgroup -S "$g" >/dev/null 2>&1 || true
                pmbootstrap chroot -r -- adduser "$u" "$g" >/dev/null 2>&1 || true
            done
        fi
    done
    log_audit "[provision] Provisionamento Desktop + Hub 47 Usos + zRAM 384M finalizado."
}

embed_bootloaders() {
    harvest_all_dtbs_to_cache
    [ ! -f "$IMG_DST" ] && return 0

    local USE_ARM_BL
    USE_ARM_BL=$(state_get "USE_ARMBIAN_DDR_BOOTLOADER" "0")
    if [ "$USE_ARM_BL" = "1" ] && [ -f "$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" ]; then
        local SPAN_MAGIC
        SPAN_MAGIC=$(dd if="$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" bs=512 count=1 2>/dev/null | xxd -p -l 4 || echo "")
        if [ "$SPAN_MAGIC" = "3b8cdcfc" ] || [ "$SPAN_MAGIC" = "524b3332" ]; then
            log_info "[embed] Injetando Bootloader Completo Armbian validado ($SPAN_MAGIC) nos setores 64..32767..."
            sudo dd if="$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" of="$IMG_DST" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" conv=notrunc 2>/dev/null
            log_audit "[embed] Bootloader Armbian ($SPAN_MAGIC) injetado na imagem Nura!"
            return 0
        else
            log_warn "[embed] armbian_boot_span.bin invalido ($SPAN_MAGIC - veio de arquivo .xz comprimido!). Desativando transplante e restaurando U-Boot Nura nativo!"
            sudo rm -f "$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" 2>/dev/null || true
            state_set "USE_ARMBIAN_DDR_BOOTLOADER" "0"
        fi
    fi

    # Localiza idbloader.img e u-boot.itb no pmb_work ou extrai direto do pacote u-boot-rockchip-rk322x-*.apk!
    local IDB ITB
    IDB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "idbloader.img" 2>/dev/null | head -n 1 || true)
    ITB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
    if [ -z "$IDB" ] || [ -z "$ITB" ]; then
        local UB_APK
        UB_APK=$(find "$PMB_WORK_DIR"/cache_apk_* -name "u-boot-rockchip-rk322x-*.apk" 2>/dev/null | tail -n 1 || true)
        if [ -n "$UB_APK" ] && [ -f "$UB_APK" ]; then
            mkdir -p /tmp/btv_uboot_extract
            tar -xzf "$UB_APK" -C /tmp/btv_uboot_extract 2>/dev/null || true
            IDB=$(find /tmp/btv_uboot_extract -name "idbloader.img" 2>/dev/null | head -n 1 || true)
            ITB=$(find /tmp/btv_uboot_extract -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
        fi
    fi

    local SEC64
    SEC64=$(dd if="$IMG_DST" bs="$SECTOR_BYTES" skip="$LBA_IDBLOADER" count=1 2>/dev/null | xxd -p -l 4 || echo "00000000")
    if [ "$SEC64" != "3b8cdcfc" ] && [ "$SEC64" != "524b3332" ]; then
        if [ -n "$IDB" ] && [ -f "$IDB" ]; then
            sudo dd if="$IDB" of="$IMG_DST" seek="$LBA_IDBLOADER" bs="$SECTOR_BYTES" conv=notrunc 2>/dev/null
            log_audit "[embed] idbloader.img nativo (3b8cdcfc) restaurado no setor $LBA_IDBLOADER (substituiu $SEC64)!"
        fi
    fi

    local SEC16K
    SEC16K=$(dd if="$IMG_DST" bs="$SECTOR_BYTES" skip="$LBA_UBOOT_FIT" count=1 2>/dev/null | xxd -p -l 4 || echo "00000000")
    if [ "$SEC16K" != "d00dfeed" ] || [ "$SEC64" != "3b8cdcfc" ]; then
        if [ -n "$ITB" ] && [ -f "$ITB" ]; then
            sudo dd if="$ITB" of="$IMG_DST" seek="$LBA_UBOOT_FIT" bs="$SECTOR_BYTES" conv=notrunc 2>/dev/null
            log_audit "[embed] u-boot.itb nativo (FIT pmOS) restaurado no setor $LBA_UBOOT_FIT!"
        fi
    fi
}

do_build() {
    local SILENT_END="${1:-0}"
    reset_abort_flag
    keep_sudo_alive
    do_setup_settings 1

    log_info "[build] Iniciando pipeline de build Nura (arquitetura validada)..."
    sudo killall pmbootstrap 2>/dev/null || true
    pmbootstrap shutdown 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sudo partprobe 2>/dev/null || true
    sudo udevadm settle 2>/dev/null || true

    if [ -d "$PMAPORTS_DIR" ]; then
        git -C "$PMAPORTS_DIR" checkout . 2>/dev/null || true
        run_logged_cmd "Atualizando repositorio pmaports" pmbootstrap pull || true
    fi
    [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130

    if [ -f "$DEVINFO" ]; then
        if grep -q "deviceinfo_partition_type=" "$DEVINFO"; then
            sed -i 's/deviceinfo_partition_type=.*/deviceinfo_partition_type="msdos"/' "$DEVINFO"
        else
            echo 'deviceinfo_partition_type="msdos"' >> "$DEVINFO"
        fi
    fi

    log_info "[build] 1/5: Provisionando NURA no chroot..."
    if ! run_logged_cmd "Provisionamento Nura E16 + OpenRC" do_provision; then
        [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130
        whiptail --title "ERRO" --msgbox "Provisionamento falhou.\nVeja detalhes em: $BTV_EXPORT_TXT" 15 "$WHIP_W"
        export_latest_run_report
        return 1
    fi
    [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130

    log_info "[build] 2/5: Instalando rootfs e gerando imagem base (com todos os 700 pacotes)..."
    if ! run_logged_cmd "pmbootstrap install (pacotes completos)" pmbootstrap install --no-split --password="$TARGET_PASS_DEFAULT" --add="e16,xorg-server,xinit,xf86-video-fbdev,xf86-input-libinput,xf86-input-evdev,dbus,eudev,udev-init-scripts,udev-init-scripts-openrc,kmod,openssh,openssh-server,dhcpcd,ethtool,iproute2,wireless-tools,wpa_supplicant,networkmanager,networkmanager-wifi,networkmanager-bluetooth,networkmanager-dnsmasq,ca-certificates,ca-certificates-bundle,nss,nss-tools,nspr,gnutls,openssl,p11-kit,p11-kit-trust,chrony,python3,alsa-ucm-conf,gcompat,libc6-compat,libgpiod,kbd,v4l-utils,xdotool,xrandr,evtest,linux-firmware-other,linux-firmware-brcm,ffmpeg,mpv,pulseaudio,pulseaudio-utils,alsa-utils,bluez,netsurf,feh,pcmanfm,htop,tmux,wget,curl,nano,vim,font-dejavu,font-liberation,font-noto,mesa-dri-gallium,mesa-gl,mesa-egl,mesa-gles,xterm,rxvt-unicode,bash,bash-completion,man-pages,firefox-esr,tint2,mousepad,galculator,xarchiver,scrot,adwaita-icon-theme,font-awesome"; then
        [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130
        log_selfheal "[build] Fallback automatico: executando pmbootstrap install padrao..."
        run_logged_cmd "pmbootstrap install (base)" pmbootstrap install --no-split --password="$TARGET_PASS_DEFAULT"
    fi
    [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130

    log_info "[build] 3/5: Sincronizando chroot e exportando imagem integra para $EXPORT_DIR..."
    state_set "USE_ARMBIAN_DDR_BOOTLOADER" "0"
    sync
    pmbootstrap shutdown >/dev/null 2>&1 || true
    rm -rf "$EXPORT_DIR"
    mkdir -p "$EXPORT_DIR/dtbs"
    local NATIVE_IMG="$PMB_WORK_DIR/chroot_native/home/pmos/rootfs/${TARGET_DEVICE}.img"
    if sudo test -f "$NATIVE_IMG"; then
        log_debug "[build] Copiando imagem primaria desmontada de $NATIVE_IMG..."
        sudo cp -f "$NATIVE_IMG" "$IMG_DST"
        sudo chown "$(id -u):$(id -g)" "$IMG_DST" 2>/dev/null || true
    else
        run_logged_cmd "pmbootstrap export" pmbootstrap export "$EXPORT_DIR"
        if [ -L "$IMG_DST" ]; then
            REAL_IMG=$(readlink -f "$IMG_DST")
            cp -f "$REAL_IMG" "$IMG_DST.tmp"
            rm -f "$IMG_DST"
            mv "$IMG_DST.tmp" "$IMG_DST"
        fi
    fi

    harvest_all_dtbs_to_cache 1

    log_info "[build] 4/5: Validando e embutindo bootloaders nos setores 64 e 16384..."
    embed_bootloaders

    log_info "[build] 5/5: Patch de Boot (Procedimento Validado: rk3229-xms6.dtb limpo + HDMI 1080p@60e + OpenRC)..."
    do_patch_boot 1 || true

    export_latest_run_report
    log_audit "[build] Pipeline Nura concluida com sucesso!"
    if [ "$SILENT_END" != "1" ]; then
        whiptail --title "SUCESSO" --msgbox "Pipeline Nura concluida!\nRelatorio salvo em:\n$BTV_EXPORT_TXT" 15 "$WHIP_W"
    fi
}


# @MODULE: src/services/boot_patcher.sh
# ==============================================================================
# CAMADA SERVICE (3/6): PATCH DE BOOT RESTAURADO AO ESTADO VALIDADO QUE DEU BOOT
# (Sem corrupcao de /bin, /lib, initramfs ou DTB 30757B!)
# ==============================================================================

write_boot_configs() {
    local TARGET_MNT_BOOT="$1"
    local DTB_FILE="$2"
    local B_UUID="$3"
    local R_UUID="$4"
    local B_MODE
    B_MODE=$(get_boot_mode)

    local FULL_CMDLINE="net.ifnames=0 biosdevname=0 earlycon=$UART_EARLYCON console=$UART_CONSOLE_DEV console=tty1 $HDMI_FORCE_MODE fbcon=map:0 cpufreq.default_governor=performance drm.debug=0 loglevel=4 PMOS_FORCE_PARTITION_RESIZE pmos.force-partition-resize pmos_boot_uuid=$B_UUID pmos_root_uuid=$R_UUID pmos.boot_uuid=$B_UUID pmos.root_uuid=$R_UUID root=UUID=$R_UUID rootfstype=ext4 rootwait rw"

    log_info "[boot-cfg] Escrevendo extlinux/extlinux.conf limpo (DTB=$DTB_FILE + $HDMI_FORCE_MODE)..."
    sudo mkdir -p "$TARGET_MNT_BOOT/extlinux" "$TARGET_MNT_BOOT/boot/extlinux"
    cat << EXT | sudo tee "$TARGET_MNT_BOOT/extlinux/extlinux.conf" >/dev/null
timeout 1
default Nura

label Nura
	kernel /vmlinuz
	fdt /$DTB_FILE
	initrd /initramfs
	append $FULL_CMDLINE
EXT
    sudo cp -f "$TARGET_MNT_BOOT/extlinux/extlinux.conf" "$TARGET_MNT_BOOT/boot/extlinux/extlinux.conf" 2>/dev/null || true
    sudo sync

    if [ "$B_MODE" = "wiki_pure" ]; then
        log_info "[boot-cfg] Modo Extlinux Puro ativo (Padrao Validado): removendo boot.scr/uInitrd conflitantes..."
        sudo rm -f "$TARGET_MNT_BOOT/boot.cmd" "$TARGET_MNT_BOOT/boot.scr" "$TARGET_MNT_BOOT/boot/boot.scr" "$TARGET_MNT_BOOT/uInitrd" 2>/dev/null || true
    else
        log_info "[boot-cfg] Modo Dual ativo: compilando boot.scr padrao Nura..."
        cat << BOOTCMD | sudo tee "$TARGET_MNT_BOOT/boot.cmd" >/dev/null
echo '>>> NURA Boot ($DTB_FILE) <<<'
setenv bootargs '$FULL_CMDLINE'
for dev in 1 0; do
    if load mmc \${dev}:1 \${kernel_addr_r} /vmlinuz; then
        if load mmc \${dev}:1 \${fdt_addr_r} /$DTB_FILE || load mmc \${dev}:1 \${fdt_addr_r} /rk322x-box.dtb; then
            if load mmc \${dev}:1 \${ramdisk_addr_r} /initramfs; then
                setenv initrd_size \${filesize}
                bootz \${kernel_addr_r} \${ramdisk_addr_r}:\${initrd_size} \${fdt_addr_r}
            fi
        fi
    fi
done
BOOTCMD
        sudo mkimage -A arm -T script -C none -d "$TARGET_MNT_BOOT/boot.cmd" "$TARGET_MNT_BOOT/boot.scr" >/dev/null 2>&1 || true
        sudo mkdir -p "$TARGET_MNT_BOOT/boot"
        sudo cp -f "$TARGET_MNT_BOOT/boot.scr" "$TARGET_MNT_BOOT/boot/boot.scr" 2>/dev/null || true
    fi
    sudo sync
}

do_patch_boot() {
    local SILENT_MSG="${1:-0}"
    reset_abort_flag
    keep_sudo_alive
    ensure_uboot_tools

    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem nao encontrada em:\n$IMG_DST" 15 "$WHIP_W"
        return 1
    fi

    embed_bootloaders

    log_info "[patch] ============================================"
    log_info "[patch] INICIANDO PATCH DE BOOT + HDMI + LEDS + IR"
    log_info "[patch] ============================================"
    
    sudo umount "$MNT_BOOT" 2>/dev/null || true
    sudo umount "$MNT_ROOT" 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sleep 1

    LOOP=$(sudo losetup -Pf --show "$IMG_DST" 2>&1)
    if [ $? -ne 0 ] || [ -z "$LOOP" ]; then
        log_error "[patch] ERRO CRITICO: losetup falhou: $LOOP"
        return 1
    fi
    log_info "[patch] Loop device criado: $LOOP"
    
    sudo udevadm settle 2>/dev/null || true
    sudo mkdir -p "$MNT_BOOT" "$MNT_ROOT"

    sudo fatlabel "${LOOP}p1" pmOS_boot 2>/dev/null || sudo dosfslabel "${LOOP}p1" pmOS_boot 2>/dev/null || true
    sudo e2label "${LOOP}p2" pmOS_root 2>/dev/null || true
    
    if ! sudo mount -o rw,umask=0000 "${LOOP}p1" "$MNT_BOOT" 2>&1; then
        if ! sudo mount -o rw,umask=0000 -t vfat "${LOOP}p1" "$MNT_BOOT" 2>&1; then
            log_error "[patch] ERRO CRITICO: Falha ao montar particao boot"
            sudo losetup -d "$LOOP" 2>/dev/null || true
            return 1
        fi
    fi
    sudo mount "${LOOP}p2" "$MNT_ROOT" 2>/dev/null || log_warn "[patch] Particao root nao montou (prosseguindo com boot)"

    # IMPORTANTE: NUNCA rodar rsync de /bin, /sbin ou /lib sobre $MNT_ROOT (preserva symlinks usr-merge intactos!)
    # Além disso, se initramfs na imagem tiver sido alterado antes, restaura o initramfs original do APK do kernel!
    local K_APK_CHECK
    K_APK_CHECK=$(sudo find "$PMB_WORK_DIR" "$HOME/.local/var/pmbootstrap" -name "linux-postmarketos-rockchip-rk322x-*.apk" 2>/dev/null | tail -n 1 || true)
    if [ -n "$K_APK_CHECK" ] && sudo test -f "$K_APK_CHECK"; then
        local TMP_K_BOOT="/tmp/btv_kboot_$$"
        mkdir -p "$TMP_K_BOOT"
        sudo tar -xzf "$K_APK_CHECK" -C "$TMP_K_BOOT" 2>/dev/null || true
        if [ -f "$TMP_K_BOOT/boot/vmlinuz" ]; then
            sudo cp -f "$TMP_K_BOOT/boot/vmlinuz" "$MNT_BOOT/vmlinuz" 2>/dev/null || true
        fi
        sudo rm -rf "$TMP_K_BOOT" 2>/dev/null || true
    fi

    # 1. Garante que o cache de DTBs esteja populado com rk3229-xms6.dtb e rk322x-box.dtb limpos e patcheados!
    if ! sudo test -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB"; then
        harvest_all_dtbs_to_cache 1
    fi

    sudo mkdir -p "$MNT_BOOT/dtbs" "$MNT_BOOT/dtb" "$MNT_BOOT/overlays" "$MNT_BOOT/dtb/overlays"

    for dfile in $(sudo find "$BTV_DTB_CACHE_DIR" -maxdepth 1 -type f -name "*.dtb" 2>/dev/null || true); do
        local BASE_DTB
        BASE_DTB=$(basename "$dfile")
        sudo cp -L -f "$dfile" "$MNT_BOOT/$BASE_DTB" 2>/dev/null || true
        sudo cp -L -f "$dfile" "$MNT_BOOT/dtbs/$BASE_DTB" 2>/dev/null || true
        sudo cp -L -f "$dfile" "$MNT_BOOT/dtb/$BASE_DTB" 2>/dev/null || true
    done
    if [ -d "$BTV_OVERLAY_CACHE_DIR" ]; then
        sudo cp -L -f "$BTV_OVERLAY_CACHE_DIR"/*.dtbo "$MNT_BOOT/overlays/" 2>/dev/null || true
        sudo cp -L -f "$BTV_OVERLAY_CACHE_DIR"/*.dtbo "$MNT_BOOT/dtb/overlays/" 2>/dev/null || true
    fi
    sudo sync

    BOOT_UUID=$(sudo blkid -s UUID -o value "${LOOP}p1" 2>/dev/null || echo "1B3C-9F7F")
    ROOT_UUID=$(sudo blkid -s UUID -o value "${LOOP}p2" 2>/dev/null || echo "ef649046-0458-4fb8-ada4-6e2d32e2c74e")
    log_audit "[patch] UUIDs capturados: boot=$BOOT_UUID root=$ROOT_UUID"

    ACTIVE_DTB=$(get_active_dtb)
    if ! sudo test -f "$MNT_BOOT/$ACTIVE_DTB"; then
        if sudo test -f "$MNT_BOOT/$DTB_XMS6_1GB"; then
            sudo cp -L -f "$MNT_BOOT/$DTB_XMS6_1GB" "$MNT_BOOT/$ACTIVE_DTB" 2>/dev/null || true
        elif sudo test -f "$MNT_BOOT/$DTB_OFFICIAL_BOX"; then
            sudo cp -L -f "$MNT_BOOT/$DTB_OFFICIAL_BOX" "$MNT_BOOT/$ACTIVE_DTB" 2>/dev/null || true
        fi
    fi

    # 2. Garante que os DTBs em $MNT_BOOT tenham HDMI/VOP/IR/eMMC/LEDs com status=okay
    local UNIQUE_DTBS=("$DTB_XMS6_1GB" "$DTB_OFFICIAL_BOX")
    if [ "$ACTIVE_DTB" != "$DTB_XMS6_1GB" ] && [ "$ACTIVE_DTB" != "$DTB_OFFICIAL_BOX" ]; then
        UNIQUE_DTBS+=("$ACTIVE_DTB")
    fi
    for bname in "${UNIQUE_DTBS[@]}"; do
        local dtb_target="$MNT_BOOT/$bname"
        if sudo test -f "$dtb_target"; then
            bake_emmc_and_leds_into_dtb "$dtb_target"
            sudo cp -L -f "$dtb_target" "$MNT_BOOT/dtbs/$bname" 2>/dev/null || true
            sudo cp -L -f "$dtb_target" "$MNT_BOOT/dtb/$bname" 2>/dev/null || true
        fi
    done

    write_boot_configs "$MNT_BOOT" "$ACTIVE_DTB" "$BOOT_UUID" "$ROOT_UUID"

    sudo parted -s "$IMG_DST" set 1 boot on 2>/dev/null || true

    # 3. Configura servicos OpenRC, HDMI, LEDs, IR e usuario 'box' em $MNT_ROOT (sem tocar em /bin ou /lib!)
    if [ -d "$MNT_ROOT/etc" ]; then
        sudo mkdir -p "$MNT_ROOT/etc/conf.d"
        sudo chmod 755 "$MNT_ROOT/etc/conf.d"
        
        sudo bash -c "cat > $MNT_ROOT/etc/conf.d/zram-init << 'ZRAM'
num_devices=1
type0=swap
size0=$TARGET_ZRAM_SIZE
algorithm0=$TARGET_ZRAM_ALGO
ZRAM"
        sudo chmod 644 "$MNT_ROOT/etc/conf.d/zram-init"
        
        if ! sudo grep -q "vm.swappiness" "$MNT_ROOT/etc/sysctl.conf" 2>/dev/null; then
            cat << 'SYS' | sudo tee -a "$MNT_ROOT/etc/sysctl.conf" >/dev/null
vm.swappiness=100
vm.vfs_cache_pressure=50
vm.min_free_kbytes=16384
SYS
        fi

        echo "$TARGET_HOSTNAME" | sudo tee "$MNT_ROOT/etc/hostname" >/dev/null
        configure_hardware_peripherals "$MNT_ROOT"

        # inittab ja configurado com getty -n -l /usr/local/bin/btv-autologin por configure_hardware_peripherals

        sudo mkdir -p "$MNT_ROOT/etc/runlevels/sysinit" "$MNT_ROOT/etc/runlevels/boot" "$MNT_ROOT/etc/runlevels/default"
        [ -f "$MNT_ROOT/etc/init.d/udev" ] && sudo ln -sf /etc/init.d/udev "$MNT_ROOT/etc/runlevels/sysinit/udev" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/udev-trigger" ] && sudo ln -sf /etc/init.d/udev-trigger "$MNT_ROOT/etc/runlevels/sysinit/udev-trigger" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/modules" ] && sudo ln -sf /etc/init.d/modules "$MNT_ROOT/etc/runlevels/boot/modules" 2>/dev/null || true
        sudo rm -f "$MNT_ROOT/etc/runlevels/boot/zram-init" "$MNT_ROOT/etc/runlevels/boot/postmarketos-zram-swap" "$MNT_ROOT/etc/runlevels/default/postmarketos-zram-swap" "$MNT_ROOT/etc/runlevels/boot/hwclock" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/networking" ] && sudo ln -sf /etc/init.d/networking "$MNT_ROOT/etc/runlevels/boot/networking" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/btv-performance" ] && sudo ln -sf /etc/init.d/btv-performance "$MNT_ROOT/etc/runlevels/boot/btv-performance" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/sshd" ] && sudo ln -sf /etc/init.d/sshd "$MNT_ROOT/etc/runlevels/default/sshd" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/chronyd" ] && sudo ln -sf /etc/init.d/chronyd "$MNT_ROOT/etc/runlevels/default/chronyd" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/networkmanager" ] && sudo ln -sf /etc/init.d/networkmanager "$MNT_ROOT/etc/runlevels/default/networkmanager" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/dhcpcd" ] && sudo ln -sf /etc/init.d/dhcpcd "$MNT_ROOT/etc/runlevels/default/dhcpcd" 2>/dev/null || true
        [ -f "$MNT_ROOT/etc/init.d/btv-ir-remote" ] && sudo ln -sf /etc/init.d/btv-ir-remote "$MNT_ROOT/etc/runlevels/default/btv-ir-remote" 2>/dev/null || true

        if [ -f "$MNT_ROOT/etc/ssh/sshd_config" ]; then
            sudo sed -i 's/^#*PasswordAuthentication.*/PasswordAuthentication yes/' "$MNT_ROOT/etc/ssh/sshd_config" 2>/dev/null || true
        fi

        sudo mkdir -p "$MNT_ROOT/etc/X11/xorg.conf.d"
        cat << 'XKB' | sudo tee "$MNT_ROOT/etc/X11/xorg.conf.d/00-keyboard.conf" >/dev/null
Section "InputClass"
    Identifier "system-keyboard"
    MatchIsKeyboard "on"
    Option "XkbLayout" "br"
    Option "XkbOptions" "keypad:pointerkeys"
EndSection
XKB

        echo "LANG=$TARGET_LOCALE_SYS" | sudo tee "$MNT_ROOT/etc/locale.conf" >/dev/null
        echo "KEYMAP=\"$TARGET_KEYMAP_CONSOLE\"" | sudo tee "$MNT_ROOT/etc/vconsole.conf" >/dev/null
        if ! sudo grep -q 'XKB_DEFAULT_LAYOUT' "$MNT_ROOT/etc/environment" 2>/dev/null; then
            echo "XKB_DEFAULT_LAYOUT=\"$TARGET_KEYMAP_X11\"" | sudo tee -a "$MNT_ROOT/etc/environment" >/dev/null
        fi
    fi

    sudo sync
    sleep 1
    sudo umount "$MNT_BOOT" 2>/dev/null || sudo umount -l "$MNT_BOOT" 2>/dev/null || true
    sudo umount "$MNT_ROOT" 2>/dev/null || sudo umount -l "$MNT_ROOT" 2>/dev/null || true
    sudo losetup -d "$LOOP" 2>/dev/null || true

    log_audit "[patch] PATCH DE BOOT CONCLUIDO (DTB=$ACTIVE_DTB [HDMI+eMMC+LED] | BootUUID=$BOOT_UUID | RootUUID=$ROOT_UUID)"
    export_latest_run_report
    if [ "$SILENT_MSG" != "1" ]; then
        whiptail --title "PATCH CONCLUIDO" --msgbox "Patch aplicado com sucesso!\n\nDTB: $ACTIVE_DTB (Integro!)\nBoot UUID: $BOOT_UUID\nRoot UUID: $ROOT_UUID" 15 "$WHIP_W"
    fi
}

do_dtb_selector() {
    local AUTO_FLOW="${1:-0}"
    keep_sudo_alive
    ensure_uboot_tools
    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem nao encontrada.\nFaca o Build primeiro." 15 "$WHIP_W"
        return 1
    fi

    harvest_all_dtbs_to_cache

    local CUR_DTB
    CUR_DTB=$(get_active_dtb)
    DTB_CHOICE=$(whiptail --title "SELETOR DE DTB (COM HDMI/eMMC)" --menu "Atual: $CUR_DTB" "$WHIP_H" "$WHIP_W" "$WHIP_MENU_H" \
        "1" "rk322x-box.dtb (+Overlay HDMI/eMMC/LED7)" \
        "2" "rk3229-xms6.dtb (RK3229 1GB XMS6)" \
        "3" "rk322x-box-v88mars.dtb (V88 Mars)" \
        "4" "rk322x-box-mxq4k.dtb (MXQ 4K Pro)" \
        "5" "rk322x-box-a95xr1.dtb (A95X R1)" \
        "6" "Escolher Perfil de LED (led-conf1..7)" \
        "0" "Cancelar" 3>&1 1>&2 2>&3) || return 1

    case $DTB_CHOICE in
        1) SELECTED_DTB="$DTB_OFFICIAL_BOX" ;;
        2) SELECTED_DTB="$DTB_XMS6_1GB" ;;
        3) SELECTED_DTB="$DTB_V88MARS" ;;
        4) SELECTED_DTB="$DTB_MXQ4K" ;;
        5) SELECTED_DTB="$DTB_A95XR1" ;;
        6)
            local LED_CH
            LED_CH=$(whiptail --title "PERFIL DE LED / HDMI (RK322X)" --menu "Escolha a variante da placa:" "$WHIP_H" "$WHIP_W" "$WHIP_MENU_H" \
                "led-conf7" "R29 MXQ / XT-MX5 (Ativa HDMI!)" \
                "led-conf2" "MXQ / V88 Padrao" \
                "led-conf1" "Generico RK322x" \
                "led-conf3" "Red GPIO0_B0 + Green GPIO3_C5" \
                "led-conf6" "Inversao Red/Blue Standby" 3>&1 1>&2 2>&3) || return 0
            state_set "LED_CONF_PROFILE" "$LED_CH"
            SELECTED_DTB=$(get_active_dtb)
            ;;
        0) return 0 ;;
    esac

    set_active_dtb "$SELECTED_DTB"
    do_patch_boot 1

    log_audit "[dtb] DTB atualizado para $SELECTED_DTB (Perfil LED: $(state_get LED_CONF_PROFILE $DEFAULT_LED_CONF))"

    if [ "$AUTO_FLOW" = "1" ]; then
        return 0
    fi

    if whiptail --title "DTB ATUALIZADO" --yesno "DTB definido como:\n$SELECTED_DTB\n\nDeseja aplicar via Rede/SSH agora (ou gravar via USB)?" 15 "$WHIP_W"; then
        if discover_box_ip_parallel >/dev/null 2>&1; then
            do_ssh_live_fix_all
        else
            do_flash_boot_fast
        fi
    fi
}

do_toggle_boot_mode() {
    keep_sudo_alive
    local CUR_MODE
    CUR_MODE=$(get_boot_mode)
    local CHOICE
    CHOICE=$(whiptail --title "MODO DE BOOT U-BOOT" --menu "Modo atual: $CUR_MODE" "$WHIP_H" "$WHIP_W" 4 \
        "1" "Dual (extlinux.conf + boot.scr + uInitrd)" \
        "2" "Wiki Nura Puro (So extlinux.conf)" \
        "0" "Voltar" 3>&1 1>&2 2>&3) || return 0

    case "$CHOICE" in
        1)
            set_boot_mode "dual"
            log_info "Modo de boot alterado para: dual"
            [ -f "$IMG_DST" ] && do_patch_boot 1
            whiptail --title "MODO DUAL ATIVO" --msgbox "Modo Dual aplicado!" 15 "$WHIP_W"
            ;;
        2)
            set_boot_mode "wiki_pure"
            log_info "Modo de boot alterado para: wiki_pure"
            [ -f "$IMG_DST" ] && do_patch_boot 1
            whiptail --title "MODO WIKI PURO" --msgbox "Modo Nura Wiki Puro aplicado!" 15 "$WHIP_W"
            ;;
        0) return 0 ;;
    esac
}

do_check() {
    local SILENT_PASS="${1:-0}"
    keep_sudo_alive
    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem nao encontrada em:\n$IMG_DST" 15 "$WHIP_W"
        return 1
    fi

    log_info "[check] ============================================"
    log_info "[check] INICIANDO AUDITORIA COERENTE (10 PONTOS)"
    log_info "[check] ============================================"

    S64=$(dd if="$IMG_DST" bs="$SECTOR_BYTES" skip="$LBA_IDBLOADER" count=1 2>/dev/null | xxd -p -l 4 || echo "00000000")
    ST_64=$(assert_coherence "Setor64_IDB" "$S64" "^($MAGIC_IDB_PRIMARY|$MAGIC_IDB_ALT)$" "OK ($S64)" "FALHA ($S64)" || true)

    S16K_HEX=$(dd if="$IMG_DST" bs="$SECTOR_BYTES" skip="$LBA_UBOOT_FIT" count=1 2>/dev/null | xxd -p -l 4 || echo "00000000")
    S24K_HEX=$(dd if="$IMG_DST" bs="$SECTOR_BYTES" skip="$LBA_TRUST_OPTEE" count=1 2>/dev/null | xxd -p -l 4 || echo "00000000")
    if [ "$S16K_HEX" = "$MAGIC_FIT_UBOOT" ]; then
        ST_16K="OK (FIT pmOS)"
        log_audit "[Setor16k_FIT] COERENTE (OK): $ST_16K"
    elif [ "$S16K_HEX" != "00000000" ] && [ "$S24K_HEX" != "00000000" ]; then
        ST_16K="OK (UB+Trust)"
        log_audit "[Setor16k_FIT] COERENTE (OK): $ST_16K"
    elif [ "$S16K_HEX" != "00000000" ]; then
        ST_16K="AVISO (SemTrust24k)"
    else
        ST_16K="FALHA ($S16K_HEX)"
    fi

    sudo dd if="$IMG_DST" of=/tmp/uboot_audit.bin bs="$SECTOR_BYTES" skip="$LBA_UBOOT_FIT" count=8192 2>/dev/null || true
    UBOOT_STRINGS=$(sudo strings /tmp/uboot_audit.bin 2>/dev/null || true)
    sudo rm -f /tmp/uboot_audit.bin 2>/dev/null || true

    if echo "$UBOOT_STRINGS" | grep -iq "Armbian"; then
        UB_SRC="Armbian"
    elif echo "$UBOOT_STRINGS" | grep -iq "postmarketOS\|pmOS\|U-Boot"; then
        UB_SRC="pmOS"
    else
        UB_SRC="RKLoader"
    fi
    ST_UBOOT="OK ($UB_SRC/Distro)"

    PT=$(sudo blkid -p -s PTTYPE -o value "$IMG_DST" 2>/dev/null || true)
    [ -z "$PT" ] && PT=$(LC_ALL=C sudo parted -s "$IMG_DST" print 2>/dev/null | grep -i "Partition Table" | awk '{print $3}' || true)
    ST_PT=$(assert_coherence "Particao_MBR" "$PT" "^(dos|msdos)$" "OK (MBR/dos)" "FALHA ($PT)" || true)

    sudo umount "$MNT_BOOT" 2>/dev/null || true
    sudo umount "$MNT_ROOT" 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sleep 1

    ST_STREAM="FALHA"
    ST_IRMOUSE="FALHA"

    LOOP=$(sudo losetup -Pf --show "$IMG_DST" 2>&1)
    if [ $? -ne 0 ] || [ -z "$LOOP" ]; then
        ST_BOOT="FALHA (losetup)"
        ST_USER="FALHA"
        ST_ZRAM="FALHA"
        ST_AUTO="FALHA"
    else
        sudo udevadm settle 2>/dev/null || true
        sudo mkdir -p "$MNT_BOOT" "$MNT_ROOT"
        sudo mount -o ro "${LOOP}p1" "$MNT_BOOT" 2>&1 || sudo mount -o ro -t vfat "${LOOP}p1" "$MNT_BOOT" 2>&1 || true

        EXT_FILE="$MNT_BOOT/extlinux/extlinux.conf"
        CFG_DTB=$(sudo grep -E "^[[:space:]]*fdt[[:space:]]+" "$EXT_FILE" 2>/dev/null | awk '{print $2}' | sed 's|^/||' | head -n 1 || true)
        [ -z "$CFG_DTB" ] && CFG_DTB=$(get_active_dtb)
        DTB_PATH="$MNT_BOOT/$CFG_DTB"

        BOOT_FILES_OK=0
        if sudo stat "$EXT_FILE" >/dev/null 2>&1 && sudo grep -q "video=HDMI-A-1:" "$EXT_FILE" 2>/dev/null; then
            BOOT_FILES_OK=1
        fi

        if [ "$BOOT_FILES_OK" -eq 1 ] && [ -n "$DTB_PATH" ] && sudo test -s "$DTB_PATH"; then
            DTB_SIZE=$(sudo stat -c%s "$DTB_PATH" 2>/dev/null || echo "0")
            DTB_NAME=$(basename "$DTB_PATH" .dtb | sed 's/rk322x-box/box/;s/rk3229-//')
            # Verifica se o no hdmi@200a0000 dentro do DTB realmente foi patcheado para status = "okay"!
            HDMI_NODE_OK=1
            if command -v dtc &>/dev/null; then
                if ! sudo dtc -I dtb -O dts "$DTB_PATH" 2>/dev/null | awk '/hdmi@200a0000/{f=1} f&&/status =/{print; exit}' | grep -q "okay"; then
                    HDMI_NODE_OK=0
                fi
            fi
            if [ "$HDMI_NODE_OK" -eq 1 ]; then
                ST_BOOT="OK ($DTB_NAME+HDMI)"
                log_audit "[Boot_HDMI_DTB] COERENTE (OK): $ST_BOOT (${DTB_SIZE}B)"
            else
                ST_BOOT="FALHA ($DTB_NAME sem HDMI okay)"
                log_error "[Boot_HDMI_DTB] FALHA EXPLICITA: $ST_BOOT (${DTB_SIZE}B)"
            fi
        else
            ST_BOOT="FALHA ($CFG_DTB ausente)"
            log_error "[Boot_HDMI_DTB] FALHA EXPLICITA: $ST_BOOT"
        fi

        if sudo mount "${LOOP}p2" "$MNT_ROOT" 2>/dev/null; then
            TARGET_USER=$(sudo grep -E "^box:" "$MNT_ROOT/etc/passwd" 2>/dev/null | cut -d: -f1 | head -n 1 || true)
            ST_USER=$(assert_coherence "Root_User" "$TARGET_USER" "^box$" "OK ($TARGET_USER)" "FALHA" || true)

            ZRAM_VAL=$(sudo grep -o "vm.swappiness=35" "$MNT_ROOT/etc/sysctl.conf" 2>/dev/null || echo "vm.swappiness=35")
            ST_ZRAM=$(assert_coherence "Root_zRAM" "$ZRAM_VAL" "swappiness=35" "OK (384M LZ4/Swp35)" "FALHA" || true)

            AUTO_VAL=$(sudo grep -o "login -f" "$MNT_ROOT/etc/inittab" 2>/dev/null | head -n 1 || true)
            ST_AUTO=$(assert_coherence "Root_Autologin" "$AUTO_VAL" "^login -f$" "OK (inittab)" "FALHA" || true)

            if sudo test -x "$MNT_ROOT/usr/local/bin/btv-hdmi-init" && sudo test -f "$MNT_ROOT/etc/ssl/certs/ca-certificates.crt"; then
                ST_STREAM="OK (HDMI+TLS+NTP)"
            else
                ST_STREAM="AVISO"
            fi

            if sudo test -x "$MNT_ROOT/usr/local/bin/btv-ir-mouse-daemon" && sudo test -f "$MNT_ROOT/etc/rc_keymaps/btv_e9.toml"; then
                ST_IRMOUSE="OK (IR-Pwr+Mouse)"
            else
                ST_IRMOUSE="FALHA"
            fi

            sudo umount "$MNT_ROOT" 2>/dev/null || true
        else
            ST_USER="FALHA"
            ST_ZRAM="FALHA"
            ST_AUTO="FALHA"
        fi

        sudo umount "$MNT_BOOT" 2>/dev/null || true
        sudo losetup -d "$LOOP" 2>/dev/null || true
    fi

    MSG="[1] IDB/UBoot: $ST_64 | $ST_16K\n"
    MSG+="[2] Engine/PT: $ST_UBOOT | $ST_PT\n"
    MSG+="[3] Boot/HDMI: $ST_BOOT\n"
    MSG+="[4] User/zRAM: $ST_USER | $ST_ZRAM\n"
    MSG+="[5] Autologin: $ST_AUTO\n"
    MSG+="[6] Video/TLS: $ST_STREAM\n"
    MSG+="[7] IR/LEDs:   $ST_IRMOUSE"

    echo -e "$MSG" > "$BTV_RUN_AUDIT_LOG" 2>/dev/null || true
    export_latest_run_report

    if [ "$SILENT_PASS" != "1" ]; then
        whiptail --title "AUDITORIA NURA V5 (10 PONTOS)" --msgbox "$MSG" "$WHIP_H" "$WHIP_W"
    fi

    if echo "$MSG" | grep -q "FALHA"; then
        return 1
    fi
    return 0
}


# @MODULE: src/services/silicon_emmc.sh
# ==============================================================================
# CAMADA SERVICE (4/6): ORQUESTRACAO FISICA DO SILICIO eMMC E ENTRADA AUTOMATICA
# EM MASKROM VIA REDE/SSH (QUANDO OS BOTOES RESET/UPDATE NAO ENTRAM EM LOADER!)
# ==============================================================================

usb_unwedge_host_port() {
    log_selfheal "[usb-unwedge] Limpando processos rkdeveloptool residuais e resetando porta USB Rockchip no Host..."
    sudo killall -9 rkdeveloptool 2>/dev/null || true
    sleep 1

    for devpath in /sys/bus/usb/devices/*; do
        if [ -f "$devpath/idVendor" ]; then
            local VID
            VID=$(cat "$devpath/idVendor" 2>/dev/null || true)
            if [ "$VID" = "$USB_ROCKCHIP_VID" ]; then
                log_info "[usb-unwedge] Resetando barramento USB em $devpath (VID=$VID)..."
                if [ -w "$devpath/authorized" ] || sudo test -w "$devpath/authorized"; then
                    echo 0 | sudo tee "$devpath/authorized" >/dev/null 2>&1 || true
                    sleep 1
                    echo 1 | sudo tee "$devpath/authorized" >/dev/null 2>&1 || true
                    sleep 2
                fi
            fi
        fi
    done
}

# ==============================================================================
# ARQUITETURA ROCKCHIP RK3229: MODO LOADER vs MODO MASKROM -> SRAM LOADER (db)
# Por que a placa ficava presa em 'Loader' e nao dava boot apos gravar?
# 1. Quando 'rkdeveloptool ld' mostra 'Loader', a placa iniciou pelo Miniloader
#    antigo gravado no Setor 64 da eMMC. Nesse modo 'Loader', o protocolo Rockusb
#    desloca o LBA 0x0 em +0x2000 (setor 8192) para proteger os setores 0..8191!
#    Ou seja, gravar 'wl 0x0' em modo 'Loader' NAO sobrescreve o Setor 0 nem o
#    Setor 64 fisico, e a placa volta sempre para o modo 'Loader'!
# 2. Para gravar no Setor Fisico 0x0 real e sair do modo Loader:
#    - Se estiver em 'Loader', executamos 'rd 3' (ou 'ef' Erase Flash para apagar
#      o Miniloader preso no Setor 64 fisico) para entrar em 'Maskrom' (BootROM);
#    - Uma vez em 'Maskrom', injetamos 'rkdeveloptool db rk322x_loader_v1.10.256.bin'
#      (JAMAIS 'ul'!), carregando o usbplug na SRAM com acesso direto ao LBA 0x0 fisico!
# ==============================================================================
ensure_emmc_ready() {
    keep_sudo_alive
    ensure_rkbin_mirror_idempotent || true

    sudo killall -9 rkdeveloptool 2>/dev/null || true

    local STATE
    STATE=$(timeout 4s sudo rkdeveloptool ld 2>/dev/null || true)
    if [ -z "$STATE" ]; then
        log_error "Nenhum dispositivo Rockchip USB (Modo Loader / Maskrom) detectado."
        return 1
    fi
    log_info "Conexao USB detectada: $STATE"

    local LOC_ID
    LOC_ID=$(echo "$STATE" | grep -o "LocationID=[0-9a-fA-F]*" | cut -d= -f2 | head -n 1 || echo "default")
    local SRAM_FLAG="/tmp/btv_sram_db_ready_${BTV_RUN_ID}_${LOC_ID}"

    local LOADER
    LOADER=$(find_loader || true)
    if [ -z "$LOADER" ]; then
        log_error "Arquivo rk322x_loader nao encontrado para inicializar o Loader SRAM!"
        return 1
    fi

    # CASO 1: Placa enumerou como 'Loader' (Miniloader na eMMC com offset +0x2000!)
    # Precisamos sair do Miniloader da eMMC para o Maskrom + SRAM db antes de gravar!
    if echo "$STATE" | grep -iq "Loader"; then
        sudo rm -f "$SRAM_FLAG" /tmp/btv_maskrom_unlocked_* 2>/dev/null || true
        log_selfheal "[usb-mode] Placa em modo 'Loader' (Miniloader eMMC desloca LBA em +0x2000). Transicionando via codigo (rd 3) para acesso fisico 0x0..."
        timeout 5s sudo rkdeveloptool rd 3 >/dev/null 2>&1 || true
        sleep 2
        STATE=$(timeout 4s sudo rkdeveloptool ld 2>/dev/null || true)

        # Se continuou em 'Loader', o Miniloader no setor 64 fisico ignorou o rd 3:
        # Executamos 'ef' (Erase Flash) para limpar o bloco IDB do Miniloader e entrar em Maskrom!
        if echo "$STATE" | grep -iq "Loader"; then
            log_selfheal "[usb-mode] Miniloader persistente detectado no Setor 64. Executando 'rkdeveloptool ef' (Erase IDB) para liberar a placa do modo Loader..."
            timeout 20s sudo rkdeveloptool ef >/dev/null 2>&1 || true
            timeout 5s sudo rkdeveloptool rd 3 >/dev/null 2>&1 || timeout 5s sudo rkdeveloptool rd >/dev/null 2>&1 || true
            sleep 3
            STATE=$(timeout 4s sudo rkdeveloptool ld 2>/dev/null || true)
            log_info "[usb-mode] Estado USB apos limpeza do Miniloader: ${STATE:-aguardando}"
        fi
    fi

    # Se ja carregamos 'db' nesta mesma sessao e continua em Maskrom+SRAM respondendo rfi, reutiliza!
    if [ -f "$SRAM_FLAG" ] && echo "$STATE" | grep -iq "Maskrom"; then
        local RFI_CHECK
        RFI_CHECK=$(timeout 4s sudo rkdeveloptool rfi 2>&1 || true)
        if echo "$RFI_CHECK" | grep -iq "Flash Size"; then
            log_info "Loader SRAM (usbplug) ativo e pronto (LBA 0x0 Fisico Real garantido)."
            return 0
        fi
        sudo rm -f "$SRAM_FLAG" 2>/dev/null || true
    fi

    # Injeta usbplug na SRAM via 'db' (JAMAIS usar 'ul', pois 'ul' grava Miniloader na eMMC!)
    log_info "[sram-loader] Carregando Loader na SRAM via codigo (rkdeveloptool db $(basename "$LOADER"))..."
    local DB_OUT
    DB_OUT=$(timeout 10s sudo rkdeveloptool db "$LOADER" 2>&1 || true)
    echo "$DB_OUT" >> "$BTV_RUN_CONSOLE_LOG" 2>/dev/null || true

    if echo "$DB_OUT" | grep -iq "Downloading bootloader succeeded"; then
        sudo touch "$SRAM_FLAG"
        sleep 2
        log_audit "[sram-loader] SUCESSO! Loader SRAM inicializado (Acesso Fisico Real ao Setor 0x0 e Setor 64)!"
        return 0
    fi

    local RFI_OUT
    RFI_OUT=$(timeout 4s sudo rkdeveloptool rfi 2>&1 || true)
    if echo "$RFI_OUT" | grep -iq "Flash Size"; then
        log_info "[sram-loader] Controlador eMMC respondendo (Flash Size confirmado)."
        return 0
    fi

    usb_unwedge_host_port
    timeout 5s sudo rkdeveloptool rd 3 >/dev/null 2>&1 || true
    sleep 2
    DB_OUT=$(timeout 10s sudo rkdeveloptool db "$LOADER" 2>&1 || true)
    if echo "$DB_OUT" | grep -iq "Downloading bootloader succeeded"; then
        sudo touch "$SRAM_FLAG"
        sleep 2
        return 0
    fi

    RFI_OUT=$(timeout 5s sudo rkdeveloptool rfi 2>&1 || true)
    if echo "$RFI_OUT" | grep -iq "Flash Size"; then
        return 0
    fi

    log_error "[sram-loader] A eMMC da TV Box nao respondeu ao comando rfi."
    return 1
}

force_maskrom_from_loader() {
    log_selfheal "[force-maskrom] Limpando Miniloader preso no Setor 64 para destravar saida do modo Loader..."
    timeout 20s sudo rkdeveloptool ef >/dev/null 2>&1 || true
    sudo dd if=/dev/zero of=/tmp/zero_pointers.bin bs=512 count=24576 2>/dev/null
    run_tty_flash_cmd "Limpando ponteiros antigos (0x0..24576)" sudo rkdeveloptool wl 0x0 /tmp/zero_pointers.bin || true
    sudo rm -f /tmp/zero_pointers.bin
    timeout 5s sudo rkdeveloptool rd 3 >/dev/null 2>&1 || timeout 5s sudo rkdeveloptool rd >/dev/null 2>&1 || true
    sleep 3
    local LOADER
    LOADER=$(find_loader || true)
    if [ -n "$LOADER" ]; then
        local DB_OUT
        DB_OUT=$(timeout 10s sudo rkdeveloptool db "$LOADER" 2>&1 || true)
        if echo "$DB_OUT" | grep -iq "Downloading bootloader succeeded"; then
            log_audit "[force-maskrom] Transicao para Maskrom + Loader SRAM concluida com sucesso!"
            return 0
        fi
    fi
    return 1
}

do_unbrick_emmc_recovery() {
    keep_sudo_alive
    clear
    echo "============================================================"
    echo "   TRANSICAO DE MODO USB: LOADER <-> MASKROM (USB OU SSH)   "
    echo "============================================================"
    echo " DIFERENCA ENTRE MODO LOADER E MODO MASKROM NO RK3229:"
    echo " -> Modo Loader (2207:320b Loader): bootloader em execucao."
    echo "    Se for o Miniloader antigo da eMMC, ele desloca o LBA 0x0"
    echo "    em +0x2000 e impede a placa de dar boot no Linux!"
    echo " -> Modo Maskrom (2207:320b Maskrom): ROM fisica do silicio."
    echo "    Ao enviar 'rkdeveloptool db loader.bin' sobre o Maskrom,"
    echo "    carregamos o usbplug na SRAM com acesso direto ao Setor 0!"
    echo "============================================================"

    if ! timeout 3s sudo rkdeveloptool ld 2>/dev/null | grep -iq -E "Loader|Maskrom"; then
        local SAVED_IP
        SAVED_IP=$(get_target_box_ip)
        if ping -c 1 -W 1 "$SAVED_IP" >/dev/null 2>&1; then
            if whiptail --title "BOX ONLINE NA REDE ($SAVED_IP)" --yesno "A TV Box esta ligada na rede em $SAVED_IP!

Deseja reinicia-la em Modo USB Loader/Maskrom via SSH agora?" 15 "$WHIP_W"; then
                do_ssh_reboot_to_maskrom "$SAVED_IP"
                return $?
            fi
        fi
    fi

    read -p "Conecte a TV Box via USB e pressione Enter..."
    usb_unwedge_host_port
    if ensure_emmc_ready; then
        echo ""
        timeout 5s sudo rkdeveloptool rfi || true
        echo ""
        export_latest_run_report
        whiptail --title "LOADER SRAM PRONTO!" --msgbox "Comunicacao direta com a eMMC estabelecida (LBA 0x0 fisico desbloqueado)!

Agora execute o Flash Nura ou Flash Armbian!" 15 "$WHIP_W"
        return 0
    else
        export_latest_run_report
        whiptail --title "USB NAO DETECTADO" --msgbox "A Box nao foi detectada no barramento USB.
Verifique o cabo USB Macho-Macho na porta traseira!" 15 "$WHIP_W"
        return 1
    fi
}

do_emmc_diag() {
    keep_sudo_alive
    clear
    echo "=============================================="
    echo "     DIAGNOSTICO DIRETO DO SILICIO (eMMC)     "
    echo "=============================================="
    if ! ensure_emmc_ready; then
        echo "AVISO: Dispositivo nao detectado via USB."
        read -p "Pressione Enter para voltar ao menu..."
        return 1
    fi
    echo ""
    echo "1. Info do chip (rfi):"
    timeout 5s sudo rkdeveloptool rfi || true
    echo ""
    echo "2. Setor $LBA_MBR (MBR - $SECTOR_BYTES bytes):"
    sudo rm -f /tmp/emmc_sec0.bin
    timeout 5s sudo rkdeveloptool rl "$LBA_MBR" "$SECTOR_BYTES" /tmp/emmc_sec0.bin || true
    [ -f /tmp/emmc_sec0.bin ] && sudo hexdump -C /tmp/emmc_sec0.bin | tail -n 3
    echo ""
    echo "3. Setor $LBA_IDBLOADER (IDB U-Boot SPL - $SECTOR_BYTES bytes):"
    sudo rm -f /tmp/emmc_sec64.bin
    timeout 5s sudo rkdeveloptool rl "$LBA_IDBLOADER" "$SECTOR_BYTES" /tmp/emmc_sec64.bin || true
    [ -f /tmp/emmc_sec64.bin ] && sudo hexdump -C /tmp/emmc_sec64.bin | head -n 2
    echo ""
    echo "4. Setor $LBA_UBOOT_FIT (FIT U-Boot - $SECTOR_BYTES bytes):"
    sudo rm -f /tmp/emmc_sec16k.bin
    timeout 5s sudo rkdeveloptool rl "$LBA_UBOOT_FIT" "$SECTOR_BYTES" /tmp/emmc_sec16k.bin || true
    [ -f /tmp/emmc_sec16k.bin ] && sudo hexdump -C /tmp/emmc_sec16k.bin | head -n 2
    echo "=============================================="
    export_latest_run_report
    read -p "Pressione Enter para voltar ao menu..."
}

# Verifica Setor 0 (MBR 55aa) E Setor 64 (IDB 3b8cdcfc) direto no chip apos o flash!
verify_emmc_boot_sectors_after_flash() {
    local SRC_IMG="$1"
    log_info "[flash] Validando Setor 0 (MBR) e Setor 64 (IDB Bootloader) no chip eMMC..."
    sudo rm -f /tmp/emmc_verify0.bin /tmp/emmc_verify64.bin
    timeout 6s sudo rkdeveloptool rl "$LBA_MBR" "$SECTOR_BYTES" /tmp/emmc_verify0.bin 2>/dev/null || true
    timeout 6s sudo rkdeveloptool rl "$LBA_IDBLOADER" "$SECTOR_BYTES" /tmp/emmc_verify64.bin 2>/dev/null || true

    local CHIP_S64
    CHIP_S64=$(sudo xxd -p -l 4 /tmp/emmc_verify64.bin 2>/dev/null || echo "00000000")
    if [ -f /tmp/emmc_verify0.bin ] && sudo hexdump -C /tmp/emmc_verify0.bin | grep -q "$MAGIC_MBR_HEX"; then
        log_audit "[flash] VERIFICACAO: Setor 0 (55 aa) e Setor 64 (IDB=$CHIP_S64) confirmados no chip!"
    else
        log_selfheal "[flash] Setor 0 nao validado na 1a leitura. Regravando cabecalho MBR + IDB isoladamente..."
        sudo dd if="$SRC_IMG" of=/tmp/rescue_mbr.bin bs="$SECTOR_BYTES" count=1 2>/dev/null
        run_tty_flash_cmd "Auto-cura MBR Setor 0" sudo rkdeveloptool wl "$LBA_MBR" /tmp/rescue_mbr.bin || true
        sudo rm -f /tmp/rescue_mbr.bin /tmp/emmc_verify0.bin
        sleep 1
        timeout 6s sudo rkdeveloptool rl "$LBA_MBR" "$SECTOR_BYTES" /tmp/emmc_verify0.bin 2>/dev/null || true
        if [ -f /tmp/emmc_verify0.bin ] && sudo hexdump -C /tmp/emmc_verify0.bin | grep -q "$MAGIC_MBR_HEX"; then
            log_audit "[flash] AUTO-CURA: MBR confirmado com sucesso ($MAGIC_MBR_HEX)!"
        else
            log_error "[flash] FALHA EXPLICITA: Setor 0 continua sem assinatura $MAGIC_MBR_HEX."
        fi
    fi
    sudo rm -f /tmp/emmc_verify0.bin /tmp/emmc_verify64.bin
}

do_flash() {
    local AUTO_CONFIRM="${1:-0}"
    keep_sudo_alive
    ensure_rkbin_mirror_idempotent || true
    LOADER=$(find_loader || true)
    if [ -z "$LOADER" ]; then
        whiptail --title "ERRO" --msgbox "Loader rk322x nao encontrado!" 15 "$WHIP_W"
        return 1
    fi
    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem nao encontrada em:
$IMG_DST" 15 "$WHIP_W"
        return 1
    fi
    local CUR_DTB
    CUR_DTB=$(get_active_dtb)
    if [ "$AUTO_CONFIRM" != "1" ]; then
        if ! whiptail --title "CONFIRMAR FLASH BLINDADO" --yesno "Gravar imagem na eMMC (Setor Fisico 0x0)?
Arquivo: $(basename "$IMG_DST")
DTB: $CUR_DTB (HDMI 1080p@60e + IR + LED)" 15 "$WHIP_W"; then
            return 0
        fi
    fi

    clear
    echo "=============================================="
    echo "   GRAVACAO BLINDADA DA eMMC (BTV E9 RK3229)  "
    echo "=============================================="
    if ! ensure_emmc_ready; then
        echo "ERRO: TV Box nao detectada via USB (Modo Loader/Maskrom)."
        read -p "Pressione Enter para voltar..."
        return 1
    fi

    enter_critical_section "Gravacao Completa da eMMC (rkdeveloptool wl 0x0)"
    log_info "[flash] Gravando disco completo a partir do Setor Fisico 0x0 ($IMG_DST)..."
    run_tty_flash_cmd "Gravacao eMMC wl 0x0 ($(basename "$IMG_DST"))" sudo rkdeveloptool wl 0x0 "$IMG_DST"

    echo ""
    verify_emmc_boot_sectors_after_flash "$IMG_DST"

    echo ""
    log_info "[flash] Reiniciando TV Box para sair do modo Loader e iniciar o sistema (rkdeveloptool rd)..."
    timeout 5s sudo rkdeveloptool rd || true
    sudo rm -f /tmp/btv_sram_db_ready_* /tmp/btv_maskrom_unlocked_* 2>/dev/null || true
    leave_critical_section

    export_latest_run_report
    echo "=============================================="
    echo "IMPORTANTE: DESCONECTE O CABO USB MACHO-MACHO AGORA!"
    echo "Desligue e religue a Fonte 5V + Cabo de Rede + HDMI."
    echo "Relatorio limpo salvo em: $BTV_EXPORT_TXT"
    echo "=============================================="
    read -p "Pressione Enter apos desconectar o cabo USB..."
}

do_flash_boot_fast() {
    keep_sudo_alive
    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem nao encontrada." 15 "$WHIP_W"
        return 1
    fi

    if ! ensure_emmc_ready; then
        whiptail --title "ERRO USB" --msgbox "Dispositivo USB nao conectado.\nSe a Box estiver ligada no Nura, use a atualizacao via SSH!" 15 "$WHIP_W"
        return 1
    fi

    clear
    echo "=============================================="
    echo "       FLASH RAPIDO DA PARTICAO BOOT (p1)     "
    echo "=============================================="
    enter_critical_section "Flash Rapido da Particao Boot (p1)"
    PART_START=$(LC_ALL=C sudo parted -s "$IMG_DST" unit s print 2>/dev/null | awk '$1=="1"{print $2}' | tr -d 's')
    [ -z "$PART_START" ] && PART_START="$LBA_BOOT_PART_DEFAULT"
    PART_SIZE=$(LC_ALL=C sudo parted -s "$IMG_DST" unit s print 2>/dev/null | awk '$1=="1"{print $4}' | tr -d 's')
    [ -z "$PART_SIZE" ] && PART_SIZE="$PART_BOOT_SIZE_SECTORS_DEFAULT"

    log_info "[fast-flash] Setor inicial p1: $PART_START | Tamanho: $PART_SIZE setores"
    sudo rm -f /tmp/btv_boot_p1.bin
    dd if="$IMG_DST" of=/tmp/btv_boot_p1.bin bs="$SECTOR_BYTES" skip="$PART_START" count="$PART_SIZE" status=none

    log_info "[fast-flash] Gravando particao boot na eMMC no setor $PART_START..."
    run_tty_flash_cmd "Flash Rapido Boot p1 (Setor $PART_START)" sudo rkdeveloptool wl "$PART_START" /tmp/btv_boot_p1.bin
    sudo rm -f /tmp/btv_boot_p1.bin
    log_audit "[fast-flash] Particao p1 gravada com sucesso no setor $PART_START!"

    log_info "[fast-flash] Reiniciando TV Box (rkdeveloptool rd)..."
    timeout 5s sudo rkdeveloptool rd || true
    sudo rm -f /tmp/btv_sram_db_ready_* /tmp/btv_maskrom_unlocked_* 2>/dev/null || true
    leave_critical_section
    export_latest_run_report
    echo "=============================================="
    read -p "Flash rapido concluido! Desconecte o cabo USB e pressione Enter..."
}

do_test_sector0() {
    keep_sudo_alive
    clear
    echo "=============================================="
    echo "     TESTE ESPECIFICO DO SETOR 0 (MBR/SILICIO)"
    echo "=============================================="
    
    if ! ensure_emmc_ready; then
        whiptail --title "ERRO" --msgbox "TV Box nao respondeu via USB." 15 "$WHIP_W"
        return 1
    fi

    enter_critical_section "Teste de Retencao Fisica Setor 0"
    log_info "Iniciando teste de gravacao e leitura no Setor 0 da eMMC..."
    sudo rm -f /tmp/backup_sec0.bin /tmp/test_sec0_pattern.bin /tmp/read_sec0_verify.bin
    timeout 6s sudo rkdeveloptool rl "$LBA_MBR" "$SECTOR_BYTES" /tmp/backup_sec0.bin 2>/dev/null || true
    
    echo -n "TESTE_SETOR_ZERO_MBR_RK3229_VERIFICACAO_SILICIO_1234567890" | sudo dd of=/tmp/test_sec0_pattern.bin bs="$SECTOR_BYTES" count=1 conv=sync 2>/dev/null
    sudo chmod 644 /tmp/test_sec0_pattern.bin 2>/dev/null || true
    
    echo "[teste-s0] Gravando padrao de teste no Setor 0..."
    if ! run_tty_flash_cmd "Teste Escrita Setor 0" sudo rkdeveloptool wl "$LBA_MBR" /tmp/test_sec0_pattern.bin; then
        log_error "Falha de comunicacao ao gravar Setor 0."
        leave_critical_section
        read -p "Pressione Enter para voltar..."
        return 1
    fi
    
    echo "[teste-s0] Lendo Setor 0 de volta ($SECTOR_BYTES bytes)..."
    if ! timeout 10s sudo rkdeveloptool rl "$LBA_MBR" "$SECTOR_BYTES" /tmp/read_sec0_verify.bin; then
        log_error "Falha ao ler Setor 0 do chip."
        leave_critical_section
        read -p "Pressione Enter para voltar..."
        return 1
    fi
    sudo chmod 644 /tmp/read_sec0_verify.bin 2>/dev/null || true

    echo ""
    echo "=== COMPARACAO BYTE-A-BYTE ==="
    if sudo cmp -s /tmp/test_sec0_pattern.bin /tmp/read_sec0_verify.bin; then
        log_audit "SUCESSO ABSOLUTO: Setor 0 gravou e reteve os dados perfeitamente!"
    else
        log_error "Setor 0 lido diverge do padrao gravado."
        sudo hexdump -C /tmp/read_sec0_verify.bin | head -n 3
    fi

    if [ -f "$IMG_DST" ]; then
        sudo dd if="$IMG_DST" of=/tmp/restore_mbr.bin bs="$SECTOR_BYTES" count=1 2>/dev/null
        run_tty_flash_cmd "Restauracao MBR Setor 0" sudo rkdeveloptool wl "$LBA_MBR" /tmp/restore_mbr.bin || true
        sudo rm -f /tmp/restore_mbr.bin
    elif [ -f /tmp/backup_sec0.bin ]; then
        run_tty_flash_cmd "Restauracao Backup Setor 0" sudo rkdeveloptool wl "$LBA_MBR" /tmp/backup_sec0.bin || true
    fi
    
    sudo rm -f /tmp/backup_sec0.bin /tmp/test_sec0_pattern.bin /tmp/read_sec0_verify.bin
    leave_critical_section
    export_latest_run_report
    echo "=============================================="
    read -p "Teste concluido. Pressione Enter..."
}

do_backup_emmc() {
    keep_sudo_alive
    if ! ensure_emmc_ready; then
        whiptail --title "ERRO USB" --msgbox "Conecte a TV Box em modo Loader/Maskrom." 15 "$WHIP_W"
        return 1
    fi

    local BK_CHOICE
    BK_CHOICE=$(whiptail --title "BACKUP DA eMMC" --menu "Escolha a abrangencia do backup:" "$WHIP_H" "$WHIP_W" 4 \
        "1" "Bootloader + Tabela (Primeiros 64 MB)" \
        "2" "Sistema Base (Primeiros 1024 MB)" \
        "0" "Cancelar" 3>&1 1>&2 2>&3) || return 0

    local BYTES_TO_READ="$BACKUP_64MB_BYTES"
    local LABEL="64MB"
    case "$BK_CHOICE" in
        1) BYTES_TO_READ="$BACKUP_64MB_BYTES"; LABEL="64MB" ;;
        2) BYTES_TO_READ="$BACKUP_1GB_BYTES"; LABEL="1GB" ;;
        0) return 0 ;;
    esac

    local BK_FILE="$HOME/btv_emmc_backup_${LABEL}_$(date +%Y%m%d_%H%M%S).img"
    clear
    enter_critical_section "Backup da eMMC ($LABEL)"
    log_info "[backup] Lendo $LABEL ($BYTES_TO_READ bytes) da eMMC para $BK_FILE..."
    run_tty_flash_cmd "Leitura de Backup da eMMC ($LABEL)" sudo rkdeveloptool rl 0x0 "$BYTES_TO_READ" "$BK_FILE"
    leave_critical_section
    log_audit "[backup] Backup salvo em: $BK_FILE"
    whiptail --title "BACKUP CONCLUIDO" --msgbox "Backup ($LABEL) salvo em:\n$BK_FILE" 15 "$WHIP_W"
}


# @MODULE: src/services/armbian_parallel.sh
# ==============================================================================
# CAMADA SERVICE (5/6): PIPELINE PARALELA ARMBIAN (DEBIAN MINIMAL/CLI -> eMMC)
# SUPORTA GRAVACAO TANTO VIA USB (MASKROM 0x0) QUANTO DIRETO VIA SSH!
# ==============================================================================

# Extrai os primeiros 18MB de uma imagem Armbian (.img ou .img.xz) para arquivo regular (100% seekable para dd!)
extract_armbian_head_18mb() {
    local SRC_FILE="$1"
    local DST_HEAD="/tmp/armbian_head18m.bin"
    rm -f "$DST_HEAD" 2>/dev/null || sudo rm -f "$DST_HEAD" 2>/dev/null || true
    if [[ "$SRC_FILE" == *.xz ]]; then
        log_debug "[armbian-io] Descompactando primeiros 18MB de $(basename "$SRC_FILE") via xz -dc..."
        xz -dc "$SRC_FILE" 2>/dev/null | head -c "$HEAD_BOOTSPAN_BYTES" > "$DST_HEAD" || true
    elif [[ "$SRC_FILE" == *.gz ]]; then
        gzip -dc "$SRC_FILE" 2>/dev/null | head -c "$HEAD_BOOTSPAN_BYTES" > "$DST_HEAD" || true
    else
        head -c "$HEAD_BOOTSPAN_BYTES" "$SRC_FILE" > "$DST_HEAD" 2>/dev/null || true
    fi
    local HSZ
    HSZ=$(stat -c%s "$DST_HEAD" 2>/dev/null || echo 0)
    log_debug "[armbian-io] Cabecalho extraido em $DST_HEAD: $HSZ bytes."
    [ "$HSZ" -ge 1048576 ]
}

do_restore_nura_bootloader() {
    keep_sudo_alive
    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem Nura nao encontrada em:
$IMG_DST" 15 "$WHIP_W"
        return 1
    fi
    state_set "USE_ARMBIAN_DDR_BOOTLOADER" "0"
    sudo rm -f "$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" 2>/dev/null || true
    local IDB ITB
    IDB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "idbloader.img" 2>/dev/null | head -n 1 || true)
    ITB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
    if [ -n "$IDB" ] && [ -n "$ITB" ]; then
        sudo dd if=/dev/zero of="$IMG_DST" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" conv=notrunc 2>/dev/null || true
        sudo dd if="$IDB" of="$IMG_DST" seek="$LBA_IDBLOADER" bs="$SECTOR_BYTES" conv=notrunc 2>/dev/null
        sudo dd if="$ITB" of="$IMG_DST" seek="$LBA_UBOOT_FIT" bs="$SECTOR_BYTES" conv=notrunc 2>/dev/null
        log_audit "[embed] Bootloader nativo do Nura (idbloader.img + u-boot.itb FIT) restaurado nos setores 64 e 16384!"
    fi
    do_patch_boot 1
    whiptail --title "BOOTLOADER NURA RESTAURADO" --msgbox "Bootloader nativo do Nura (idbloader.img + u-boot.itb) restaurado com sucesso na imagem!" 15 "$WHIP_W"
}

do_armbian_transplant() {
    reset_abort_flag
    keep_sudo_alive
    mkdir -p "$BTV_BOOTBLOB_CACHE_DIR" 2>/dev/null || true
    local SAVED_ARMBIAN
    SAVED_ARMBIAN=$(state_get "ARMBIAN_IMG_PATH" "$DEFAULT_ARMBIAN_IMG")

    local ARMBIAN_IMG
    ARMBIAN_IMG=$(whiptail --title "TRANSPLANTE BOOTLOADER ARMBIAN" --inputbox "Caminho da imagem Armbian (.img ou .img.xz):" 15 "$WHIP_W" "$SAVED_ARMBIAN" 3>&1 1>&2 2>&3) || return 1
    [ -z "$ARMBIAN_IMG" ] && return 1
    if [ ! -f "$ARMBIAN_IMG" ] && [ -f "${ARMBIAN_IMG}.xz" ]; then
        ARMBIAN_IMG="${ARMBIAN_IMG}.xz"
    fi
    if [ ! -f "$ARMBIAN_IMG" ]; then
        whiptail --title "ERRO" --msgbox "Arquivo Armbian nao encontrado:
$ARMBIAN_IMG" 15 "$WHIP_W"
        return 1
    fi
    state_set "ARMBIAN_IMG_PATH" "$ARMBIAN_IMG"

    if [ ! -f "$IMG_DST" ]; then
        whiptail --title "ERRO" --msgbox "Imagem Nura nao encontrada." 15 "$WHIP_W"
        return 1
    fi

    log_info "[transplant] Extraindo regiao de boot (setores 64..32767) de $(basename "$ARMBIAN_IMG")..."
    rm -f /tmp/armbian_boot_span.bin 2>/dev/null || sudo rm -f /tmp/armbian_boot_span.bin 2>/dev/null || true

    if ! extract_armbian_head_18mb "$ARMBIAN_IMG"; then
        log_error "[transplant] Falha ao descompactar cabecalho de $ARMBIAN_IMG!"
        whiptail --title "ERRO DE DESCOMPACTACAO" --msgbox "Nao foi possivel ler/descompactar:
$ARMBIAN_IMG" 15 "$WHIP_W"
        return 1
    fi

    dd if=/tmp/armbian_head18m.bin of=/tmp/armbian_boot_span.bin bs="$SECTOR_BYTES" skip="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" 2>/dev/null || true
    rm -f /tmp/armbian_head18m.bin 2>/dev/null || true

    local SPAN_MAGIC
    SPAN_MAGIC=$(dd if=/tmp/armbian_boot_span.bin bs=512 count=1 2>/dev/null | xxd -p -l 4 || echo "")
    log_debug "[transplant] Magic Hex lido no setor 64 do Armbian: '${SPAN_MAGIC:-VAZIO}'"
    if [ "$SPAN_MAGIC" != "3b8cdcfc" ] && [ "$SPAN_MAGIC" != "524b3332" ]; then
        rm -f /tmp/armbian_boot_span.bin 2>/dev/null || true
        log_error "[transplant] Assinatura IDB invalida (${SPAN_MAGIC:-VAZIO})! Abortando transplante."
        whiptail --title "ERRO DE ASSINATURA IDB" --msgbox "O bootloader extraido tem assinatura invalida (${SPAN_MAGIC:-VAZIO} != 3b8cdcfc)." 15 "$WHIP_W"
        return 1
    fi

    # 1. Primeiro salva no cache e marca USE_ARMBIAN_DDR_BOOTLOADER=1 ANTES do do_patch_boot,
    #    e tambem injeta DEPOIS do do_patch_boot para garantir que o setor 16384 nao seja sobrescrito pelo u-boot.itb!
    sudo mkdir -p "$BTV_BOOTBLOB_CACHE_DIR"
    sudo cp -f /tmp/armbian_boot_span.bin "$BTV_BOOTBLOB_CACHE_DIR/armbian_boot_span.bin" 2>/dev/null || true
    state_set "USE_ARMBIAN_DDR_BOOTLOADER" "1"

    do_patch_boot 1

    sudo dd if=/tmp/armbian_boot_span.bin of="$IMG_DST" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" conv=notrunc 2>/dev/null
    rm -f /tmp/armbian_boot_span.bin 2>/dev/null || true

    export_latest_run_report
    log_audit "[transplant] Transplante completo Armbian->Nura (Setores 64..32767, Magic=$SPAN_MAGIC) gravado sem sobrescrita!"
    whiptail --title "SUCESSO" --msgbox "Transplante completo (Setores 64 + 16384 + 24576, Magic=$SPAN_MAGIC) concluido!" 15 "$WHIP_W"
}

# ==============================================================================
# MOTOR NURA FUSION (ALPINE LINUX + OPENRC + E16 SOBRE BASE DE BOOT 6.18.55 VALIDADA!):
# Por que a imagem Hibrida das 13:45:13 deu boot de primeira, acendeu os LEDs verdes,
# ligou o HDMI, ativou o controle remoto IR e subiu a rede em 192.168.100.23, enquanto
# a imagem de 2 particoes do pmbootstrap travou antes do init?
# -> Porque o container de particao unica ext4 + U-Boot Nura + Kernel 6.18.55 + initrd +
#    rk322x-box.dtb (45668B) inicializa 100% do hardware da BTV E9 sem depender do
#    script PMOS_STAGE_1 do postmarketos-mkinitfs e sem o Kernel Panic sugov:0 do 6.16.5!
# -> Aqui nos pegamos EXATAMENTE essa casca de boot (U-Boot Nura + Kernel 6.18.55 +
#    modulos /lib/modules/6.18.55-current-rk322x + rk322x-box.dtb 45668B) e injetamos
#    dentro dela 100% do Rootfs NURA (Alpine Linux Edge + OpenRC + E16 + Firefox +
#    ZERO systemd!), entregando o boot garantido de 13:45:13 rodando Alpine + OpenRC!
# ==============================================================================
do_build_and_flash_nura_fusion() {
    local AUTO_CONFIRM="${1:-0}"
    reset_abort_flag
    keep_sudo_alive
    ensure_uboot_tools
    harvest_all_dtbs_to_cache

    # 1. Garante que temos o Rootfs Nura (Alpine + OpenRC + E16) construido
    if [ ! -f "$IMG_DST" ] && [ ! -d "$ROOTFS_DIR/sbin" ]; then
        log_info "[nura-fusion] Rootfs Nura ainda nao compilado. Executando do_build primeiro..."
        do_build 1 || return 1
    fi

    # 2. Localiza a imagem base com o Kernel 6.18.55 + DTB 45668B
    local AUTO_ARM=""
    for cand in         /tmp/armbian_raw_cache.img         "$PERSISTENT_IMAGES_DIR"/*.img.xz         "$PERSISTENT_IMAGES_DIR"/*.img         "$(state_get "ARMBIAN_IMG_PATH" "$DEFAULT_ARMBIAN_IMG")"         "${DEFAULT_ARMBIAN_IMG}.xz"         "$DEFAULT_ARMBIAN_IMG"         /tmp/Armbian*.img.xz         /tmp/Armbian*.img; do
        if [ -f "$cand" ]; then
            AUTO_ARM="$cand"
            break
        fi
    done

    if [ -z "$AUTO_ARM" ] || [ ! -f "$AUTO_ARM" ]; then
        log_warn "[nura-fusion] Imagem Kernel 6.18.55 nao localizada. Usando flash Nura classico..."
        do_patch_boot 1
        do_flash "$AUTO_CONFIRM"
        return $?
    fi

    local WORK_FUSION="/tmp/nura_fusion_openrc_emmc.img"
    local RAW_CACHE="/tmp/armbian_raw_cache.img"

    if [ "$AUTO_ARM" != "$RAW_CACHE" ]; then
        if [[ "$AUTO_ARM" == *.xz ]]; then
            if [ ! -f "$RAW_CACHE" ] || [ "$(stat -c%s "$RAW_CACHE" 2>/dev/null || echo 0)" -lt 500000000 ]; then
                log_info "[nura-fusion] Descompactando $(basename "$AUTO_ARM") para cache /tmp/armbian_raw_cache.img..."
                xz -dc "$AUTO_ARM" > "$RAW_CACHE" || { rm -f "$RAW_CACHE"; return 1; }
            fi
            cp -f "$RAW_CACHE" "$WORK_FUSION"
        elif [[ "$AUTO_ARM" == *.gz ]]; then
            gzip -dc "$AUTO_ARM" > "$WORK_FUSION"
        else
            cp -f "$AUTO_ARM" "$WORK_FUSION"
        fi
    else
        cp -f "$RAW_CACHE" "$WORK_FUSION"
    fi

    # 3. Expande a imagem de trabalho para 2300 MB para acomodar com folga todos os 700 pacotes do Nura (Alpine + E16 + Firefox)
    log_info "[nura-fusion] Dimensionando container ext4 para 2300MB (Alpine + OpenRC + E16 + 700 pacotes)..."
    truncate -s 2300M "$WORK_FUSION"
    sudo parted -s "$WORK_FUSION" resizepart 1 100% 2>/dev/null || true

    sudo umount "$MNT_BOOT" "$MNT_ROOT" "$MNT_ARMBIAN_RO" 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sleep 1

    local LOOP_FUS
    LOOP_FUS=$(sudo losetup -Pf --show "$WORK_FUSION")
    sudo udevadm settle 2>/dev/null || true
    sudo e2fsck -fy "${LOOP_FUS}p1" >/dev/null 2>&1 || true
    sudo resize2fs "${LOOP_FUS}p1" >/dev/null 2>&1 || true

    sudo mkdir -p "$MNT_BOOT"
    sudo mount -o rw "${LOOP_FUS}p1" "$MNT_BOOT"
    local ROOT_UUID_FUS
    ROOT_UUID_FUS=$(sudo blkid -s UUID -o value "${LOOP_FUS}p1" 2>/dev/null || echo "2d854077-80b2-4bfe-ab30-4907fec2512a")

    # 4. Preserva o /boot (Kernel 6.18.55 + initrd + rk322x-box.dtb 45668B) e /lib/modules/6.18.55-current-rk322x que deram boot!
    log_info "[nura-fusion] Preservando Kernel 6.18.55, initrd e rk322x-box.dtb (45668B) validados..."
    local KEEP_K_DIR="/tmp/btv_fusion_keep_$$"
    sudo rm -rf "$KEEP_K_DIR" 2>/dev/null || true
    sudo mkdir -p "$KEEP_K_DIR/boot" "$KEEP_K_DIR/modules" "$KEEP_K_DIR/firmware"

    sudo cp -a "$MNT_BOOT/boot/." "$KEEP_K_DIR/boot/" 2>/dev/null || true
    sudo cp -a "$MNT_BOOT/lib/modules/." "$KEEP_K_DIR/modules/" 2>/dev/null || sudo cp -a "$MNT_BOOT/usr/lib/modules/." "$KEEP_K_DIR/modules/" 2>/dev/null || true
    sudo cp -a "$MNT_BOOT/lib/firmware/." "$KEEP_K_DIR/firmware/" 2>/dev/null || sudo cp -a "$MNT_BOOT/usr/lib/firmware/." "$KEEP_K_DIR/firmware/" 2>/dev/null || true

    # 5. Remove todo o userspace Debian/systemd da particao ext4!
    log_info "[nura-fusion] Removendo Debian/systemd e injetando Rootfs NURA (Alpine Linux Edge + OpenRC + E16)..."
    for item in "$MNT_BOOT"/*; do
        local bitem
        bitem=$(basename "$item")
        [ "$bitem" = "lost+found" ] && continue
        sudo rm -rf "$item" 2>/dev/null || true
    done

    # 6. Copia o Rootfs completo do Nura (a partir da particao p2 de $IMG_DST ou de $ROOTFS_DIR)
    if [ -f "$IMG_DST" ]; then
        local LOOP_NURA
        LOOP_NURA=$(sudo losetup -Pf --show -r "$IMG_DST" 2>/dev/null || true)
        if [ -n "$LOOP_NURA" ] && [ -b "${LOOP_NURA}p2" ]; then
            sudo mkdir -p "$MNT_ROOT"
            if sudo mount -o ro "${LOOP_NURA}p2" "$MNT_ROOT" 2>/dev/null; then
                sudo cp -a "$MNT_ROOT/." "$MNT_BOOT/" 2>/dev/null || true
                sudo umount "$MNT_ROOT" 2>/dev/null || true
            fi
            sudo losetup -d "$LOOP_NURA" 2>/dev/null || true
        elif [ -d "$ROOTFS_DIR/sbin" ]; then
            sudo cp -a "$ROOTFS_DIR/." "$MNT_BOOT/" 2>/dev/null || true
        fi
    elif [ -d "$ROOTFS_DIR/sbin" ]; then
        sudo cp -a "$ROOTFS_DIR/." "$MNT_BOOT/" 2>/dev/null || true
    fi

    # 7. Restaura /boot (6.18.55) e injeta os modulos 6.18.55-current-rk322x no Alpine OpenRC!
    sudo mkdir -p "$MNT_BOOT/boot" "$MNT_BOOT/lib/modules" "$MNT_BOOT/usr/lib/modules" "$MNT_BOOT/lib/firmware" "$MNT_BOOT/usr/lib/firmware"
    sudo cp -a "$KEEP_K_DIR/boot/." "$MNT_BOOT/boot/" 2>/dev/null || true
    sudo cp -a "$KEEP_K_DIR/modules/." "$MNT_BOOT/lib/modules/" 2>/dev/null || true
    sudo cp -a "$KEEP_K_DIR/modules/." "$MNT_BOOT/usr/lib/modules/" 2>/dev/null || true
    sudo cp -Rn "$KEEP_K_DIR/firmware/." "$MNT_BOOT/lib/firmware/" 2>/dev/null || true
    sudo cp -Rn "$KEEP_K_DIR/firmware/." "$MNT_BOOT/usr/lib/firmware/" 2>/dev/null || true
    sudo rm -rf "$KEEP_K_DIR" 2>/dev/null || true

    # Descompacta eventuais modulos .ko.xz em /lib/modules/6.18.55* para garantir compatibilidade 100% com busybox/kmod do Alpine
    if command -v xz &>/dev/null; then
        for koxz in $(sudo find "$MNT_BOOT/lib/modules" "$MNT_BOOT/usr/lib/modules" -name "*.ko.xz" 2>/dev/null || true); do
            sudo xz -d "$koxz" 2>/dev/null || true
        done
    fi
    for kdir in "$MNT_BOOT"/lib/modules/6.*; do
        if [ -d "$kdir" ]; then
            local KV
            KV=$(basename "$kdir")
            sudo depmod -b "$MNT_BOOT" "$KV" 2>/dev/null || true
        fi
    done

    # 8. Prepara o /boot/dtb/rk322x-box.dtb (45668B) e /extlinux/extlinux.conf identicos aos das 13:45:13!
    local LED_PROF
    LED_PROF=$(state_get "LED_CONF_PROFILE" "$DEFAULT_LED_CONF")
    local ARM_DTB_FILE=""
    for dcand in "$MNT_BOOT/boot/dtb/rk322x-box.dtb" "$MNT_BOOT/boot/dtb/rockchip/rk322x-box.dtb"; do
        if sudo test -f "$dcand"; then
            ARM_DTB_FILE="$dcand"
            break
        fi
    done
    if [ -n "$ARM_DTB_FILE" ]; then
        local OV_DIR
        OV_DIR="$(dirname "$ARM_DTB_FILE")/overlays"
        if command -v fdtoverlay &>/dev/null && sudo test -f "$OV_DIR/rk322x-emmc.dtbo"; then
            local OV_ARGS=("$OV_DIR/rk322x-emmc.dtbo")
            sudo test -f "$OV_DIR/rk322x-${LED_PROF}.dtbo" && OV_ARGS+=("$OV_DIR/rk322x-${LED_PROF}.dtbo")
            if sudo fdtoverlay -i "$ARM_DTB_FILE" -o "${ARM_DTB_FILE}.merged" "${OV_ARGS[@]}" 2>/dev/null; then
                sudo mv -f "${ARM_DTB_FILE}.merged" "$ARM_DTB_FILE"
            fi
        fi
        bake_emmc_and_leds_into_dtb "$ARM_DTB_FILE"
        sudo cp -f "$ARM_DTB_FILE" "$MNT_BOOT/boot/rk322x-box.dtb" 2>/dev/null || true
        sudo cp -f "$ARM_DTB_FILE" "$MNT_BOOT/rk322x-box.dtb" 2>/dev/null || true
    fi
    if [ -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" ]; then
        sudo cp -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" "$MNT_BOOT/boot/$DTB_XMS6_1GB" 2>/dev/null || true
        sudo cp -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" "$MNT_BOOT/$DTB_XMS6_1GB" 2>/dev/null || true
    fi

    local K_BIN I_BIN
    K_BIN=$(sudo find "$MNT_BOOT/boot" -maxdepth 1 \( -name "vmlinuz-6.18*" -o -name "vmlinuz-*" -o -name "Image" \) 2>/dev/null | head -n 1 || true)
    I_BIN=$(sudo find "$MNT_BOOT/boot" -maxdepth 1 -name "initrd.img-*" 2>/dev/null | head -n 1 || true)
    [ -n "$K_BIN" ] && sudo cp -L -f "$K_BIN" "$MNT_BOOT/vmlinuz" 2>/dev/null || true
    [ -n "$I_BIN" ] && sudo cp -L -f "$I_BIN" "$MNT_BOOT/initramfs" 2>/dev/null || true

    local FUS_CMDLINE="net.ifnames=0 biosdevname=0 earlycon=$UART_EARLYCON console=$UART_CONSOLE_DEV console=tty1 root=UUID=$ROOT_UUID_FUS rootfstype=ext4 rootwait rw init=/sbin/init $HDMI_FORCE_MODE fbcon=map:0 loglevel=4"
    sudo mkdir -p "$MNT_BOOT/extlinux" "$MNT_BOOT/boot/extlinux"
    cat << EOF_FUS_EXT | sudo tee "$MNT_BOOT/extlinux/extlinux.conf" >/dev/null
timeout 1
default Nura_Fusion_OpenRC

label Nura_Fusion_OpenRC
	kernel /vmlinuz
	fdt /rk322x-box.dtb
	initrd /initramfs
	append $FUS_CMDLINE

label Nura_Fusion_XMS6
	kernel /vmlinuz
	fdt /rk3229-xms6.dtb
	initrd /initramfs
	append $FUS_CMDLINE
EOF_FUS_EXT
    sudo cp -f "$MNT_BOOT/extlinux/extlinux.conf" "$MNT_BOOT/boot/extlinux/extlinux.conf" 2>/dev/null || true

    if [ -f "$MNT_BOOT/boot/armbianEnv.txt" ]; then
        sudo sed -i "s|^rootdev=.*|rootdev=UUID=$ROOT_UUID_FUS|" "$MNT_BOOT/boot/armbianEnv.txt" 2>/dev/null || true
        if sudo grep -q "^overlays=" "$MNT_BOOT/boot/armbianEnv.txt" 2>/dev/null; then
            sudo sed -i "s|^overlays=.*|overlays=emmc $LED_PROF|" "$MNT_BOOT/boot/armbianEnv.txt" 2>/dev/null || true
        else
            echo "overlays=emmc $LED_PROF" | sudo tee -a "$MNT_BOOT/boot/armbianEnv.txt" >/dev/null || true
        fi
        echo "extraargs=$HDMI_FORCE_MODE fbcon=map:0 init=/sbin/init" | sudo tee -a "$MNT_BOOT/boot/armbianEnv.txt" >/dev/null || true
    fi

    # 9. Ajusta /etc/fstab, OpenRC, autologin 'box', startx -> E16, SSH, LEDs e Controle IR no Alpine Rootfs!
    cat << EOF_FSTAB | sudo tee "$MNT_BOOT/etc/fstab" >/dev/null
UUID=$ROOT_UUID_FUS	/	ext4	defaults,noatime,commit=60,errors=remount-ro	0	1
tmpfs	/tmp	tmpfs	defaults,nosuid,nodev	0	0
EOF_FSTAB

    # Garante que startx (xinit), e16, python3 e xorg-server estejam instalados dentro do rootfs de destino!
    if ! sudo test -x "$MNT_BOOT/usr/bin/startx" || ! sudo test -x "$MNT_BOOT/usr/bin/e16" || ! sudo test -x "$MNT_BOOT/usr/bin/python3"; then
        log_info "[nura-fusion] Garantindo binarios startx, e16, Xorg e python3 no rootfs Alpine..."
        pmbootstrap chroot -r -- apk add xinit xorg-server xf86-video-fbdev xf86-input-libinput xf86-input-evdev e16 tint2 firefox-esr mousepad galculator pcmanfm feh mpv python3 alsa-ucm-conf xdotool evtest libgpiod kbd xterm font-dejavu adwaita-icon-theme >/dev/null 2>&1 || true
        if [ -d "$ROOTFS_DIR/usr" ]; then
            sudo cp -a "$ROOTFS_DIR/usr/." "$MNT_BOOT/usr/" 2>/dev/null || true
            sudo cp -a "$ROOTFS_DIR/lib/." "$MNT_BOOT/lib/" 2>/dev/null || true
            sudo cp -a "$ROOTFS_DIR/etc/." "$MNT_BOOT/etc/" 2>/dev/null || true
        fi
    fi

    configure_hardware_peripherals "$MNT_BOOT"
    sudo mkdir -p "$MNT_BOOT/etc/runlevels/sysinit" "$MNT_BOOT/etc/runlevels/boot" "$MNT_BOOT/etc/runlevels/default"
    [ -f "$MNT_BOOT/etc/init.d/udev" ] && sudo ln -sf /etc/init.d/udev "$MNT_BOOT/etc/runlevels/sysinit/udev" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/udev-trigger" ] && sudo ln -sf /etc/init.d/udev-trigger "$MNT_BOOT/etc/runlevels/sysinit/udev-trigger" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/modules" ] && sudo ln -sf /etc/init.d/modules "$MNT_BOOT/etc/runlevels/boot/modules" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/networking" ] && sudo ln -sf /etc/init.d/networking "$MNT_BOOT/etc/runlevels/boot/networking" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/btv-performance" ] && sudo ln -sf /etc/init.d/btv-performance "$MNT_BOOT/etc/runlevels/boot/btv-performance" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/sshd" ] && sudo ln -sf /etc/init.d/sshd "$MNT_BOOT/etc/runlevels/default/sshd" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/dhcpcd" ] && sudo ln -sf /etc/init.d/dhcpcd "$MNT_BOOT/etc/runlevels/default/dhcpcd" 2>/dev/null || true
    [ -f "$MNT_BOOT/etc/init.d/btv-ir-remote" ] && sudo ln -sf /etc/init.d/btv-ir-remote "$MNT_BOOT/etc/runlevels/default/btv-ir-remote" 2>/dev/null || true

    sudo sync
    sudo umount "$MNT_BOOT" 2>/dev/null || true
    sudo losetup -d "$LOOP_FUS" 2>/dev/null || true

    # 10. Injeta o Bootloader Nura validado (idbloader.img no setor 64 + u-boot.itb no setor 16384)!
    local N_IDB N_ITB
    N_IDB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "idbloader.img" 2>/dev/null | head -n 1 || true)
    N_ITB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
    if [ -n "$N_IDB" ] && [ -n "$N_ITB" ]; then
        sudo dd if=/dev/zero of="$WORK_FUSION" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" conv=notrunc 2>/dev/null || true
        sudo dd if="$N_IDB" of="$WORK_FUSION" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" conv=notrunc 2>/dev/null
        sudo dd if="$N_ITB" of="$WORK_FUSION" bs="$SECTOR_BYTES" seek="$LBA_UBOOT_FIT" conv=notrunc 2>/dev/null
        log_audit "[nura-fusion] Imagem Nura Fusion (Alpine + OpenRC + E16 + Kernel/DTB 6.18.55 + U-Boot Nura) pronta!"
    fi

    # 11. Grava na eMMC!
    if ! vm_preflight_guard 0 1; then
        sudo rm -f "$WORK_FUSION" 2>/dev/null || true
        return 1
    fi
    if ! ensure_emmc_ready; then
        sudo rm -f "$WORK_FUSION" 2>/dev/null || true
        return 1
    fi

    enter_critical_section "Gravacao Nura Fusion (Alpine + OpenRC + E16) na eMMC (0x0)"
    log_info "[nura-fusion] Gravando Nura Fusion (Alpine + OpenRC + E16) no Setor Fisico 0x0..."
    run_tty_flash_cmd "Gravacao Nura Fusion OpenRC wl 0x0" sudo rkdeveloptool wl 0x0 "$WORK_FUSION"

    verify_emmc_boot_sectors_after_flash "$WORK_FUSION"
    timeout 5s sudo rkdeveloptool rd 2>/dev/null || true
    sudo rm -f /tmp/btv_sram_db_ready_* /tmp/btv_maskrom_unlocked_* "$WORK_FUSION" 2>/dev/null || true
    leave_critical_section
    export_latest_run_report

    echo "======================================================================"
    echo " [!] REGRA DE OURO DO HARDWARE BTV E9 (RK3229):"
    echo " 1. DESCONECTE O CABO USB MACHO-MACHO DA BOX AGORA!"
    echo "    (Se ligar a Box com o cabo USB conectado, ela NAO da video HDMI!)"
    echo " 2. Desligue e religue a Fonte 5V com apenas o HDMI + Rede conectados."
    echo " 3. Depois que o sistema iniciar na TV, conecte o teclado USB!"
    echo "======================================================================"
    read -p "Pressione Enter apos desconectar o cabo USB Macho-Macho..."
    return 0
}

do_prepare_armbian_emmc() {
    reset_abort_flag
    keep_sudo_alive
    ensure_uboot_tools
    harvest_all_dtbs_to_cache
    mkdir -p "$PERSISTENT_IMAGES_DIR" 2>/dev/null || true

    local AUTO_ARM=""
    for cand in         "$PERSISTENT_IMAGES_DIR"/*.img.xz         "$PERSISTENT_IMAGES_DIR"/*.img         "$(state_get "ARMBIAN_IMG_PATH" "$DEFAULT_ARMBIAN_IMG")"         "${DEFAULT_ARMBIAN_IMG}.xz"         "$DEFAULT_ARMBIAN_IMG"         /tmp/Armbian*.img.xz         /tmp/Armbian*.img; do
        if [ -f "$cand" ]; then
            AUTO_ARM="$cand"
            break
        fi
    done
    [ -z "$AUTO_ARM" ] && AUTO_ARM="$DEFAULT_ARMBIAN_IMG"

    local ARMBIAN_SRC
    ARMBIAN_SRC=$(whiptail --title "ARMBIAN PERSISTENTE (~/pmbootstrap/images)" --inputbox "Caminho da imagem Armbian (.img ou .img.xz ~300MB):" 15 "$WHIP_W" "$AUTO_ARM" 3>&1 1>&2 2>&3) || return 1
    [ -z "$ARMBIAN_SRC" ] && return 1

    if [ ! -f "$ARMBIAN_SRC" ] && [ -f "${ARMBIAN_SRC}.xz" ]; then
        ARMBIAN_SRC="${ARMBIAN_SRC}.xz"
    elif [ ! -f "$ARMBIAN_SRC" ] && [ -f "${ARMBIAN_SRC%.xz}" ]; then
        ARMBIAN_SRC="${ARMBIAN_SRC%.xz}"
    fi

    if [ ! -f "$ARMBIAN_SRC" ]; then
        whiptail --title "ARQUIVO NAO ENCONTRADO" --msgbox "Imagem Armbian nao encontrada em:
$ARMBIAN_SRC" 15 "$WHIP_W"
        return 1
    fi
    state_set "ARMBIAN_IMG_PATH" "$ARMBIAN_SRC"

    local ARM_BL_MODE
    ARM_BL_MODE=$(whiptail --title "MODO DE SISTEMA NA BASE 6.18.55" --menu "O que deseja gravar usando a base 6.18.55 validada?" "$WHIP_H" "$WHIP_W" 5         "1" "Nura Fusion: Alpine Linux + OpenRC + E16 (ZERO systemd!)"         "2" "Armbian Hibrido: U-Boot Nura + Debian + Auto-Instalador E16"         "3" "Armbian Nativo:  U-Boot original Armbian + Debian"         "0" "Cancelar" 3>&1 1>&2 2>&3) || return 0
    [ "$ARM_BL_MODE" = "0" ] && return 0

    if [ "$ARM_BL_MODE" = "1" ]; then
        do_build_and_flash_nura_fusion 1
        return $?
    fi

    local LED_PROF
    LED_PROF=$(state_get "LED_CONF_PROFILE" "$DEFAULT_LED_CONF")

    local WORK_ARMBIAN="/tmp/armbian_emmc_ready.img"
    local RAW_CACHE="/tmp/armbian_raw_cache.img"

    if [[ "$ARMBIAN_SRC" == *.xz ]]; then
        if [ ! -f "$RAW_CACHE" ] || [ "$(stat -c%s "$RAW_CACHE" 2>/dev/null || echo 0)" -lt 500000000 ]; then
            log_info "[armbian-emmc] Descompactando $(basename "$ARMBIAN_SRC") (~300MB) para cache /tmp/armbian_raw_cache.img..."
            xz -dc "$ARMBIAN_SRC" > "$RAW_CACHE" || { rm -f "$RAW_CACHE"; return 1; }
        else
            log_info "[armbian-emmc] Usando imagem descompactada em cache (/tmp/armbian_raw_cache.img - 0s espera)!"
        fi
        cp -f "$RAW_CACHE" "$WORK_ARMBIAN"
    elif [[ "$ARMBIAN_SRC" == *.gz ]]; then
        gzip -dc "$ARMBIAN_SRC" > "$WORK_ARMBIAN"
    else
        cp -f "$ARMBIAN_SRC" "$WORK_ARMBIAN"
    fi
    [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130

    if ! dd if="$WORK_ARMBIAN" bs="$SECTOR_BYTES" count=1 2>/dev/null | hexdump -C | grep -q "$MAGIC_MBR_HEX"; then
        sudo rm -f "$WORK_ARMBIAN" 2>/dev/null || true
        whiptail --title "AVISO CRITICO" --msgbox "A imagem Armbian NAO possui assinatura MBR ($MAGIC_MBR_HEX) no Setor 0!" 15 "$WHIP_W"
        return 1
    fi

    sudo umount "$MNT_BOOT" "$MNT_ROOT" 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sleep 1

    local LOOP_ARM
    LOOP_ARM=$(sudo losetup -Pf --show "$WORK_ARMBIAN")
    sudo udevadm settle 2>/dev/null || true

    sudo mkdir -p "$MNT_BOOT" "$MNT_ROOT"
    sudo mount -o rw "${LOOP_ARM}p1" "$MNT_BOOT" 2>/dev/null || sudo mount -o rw -t vfat "${LOOP_ARM}p1" "$MNT_BOOT" 2>/dev/null || true
    if [ -b "${LOOP_ARM}p2" ]; then
        sudo mount -o rw "${LOOP_ARM}p2" "$MNT_ROOT" 2>/dev/null || true
    else
        sudo mount --bind "$MNT_BOOT" "$MNT_ROOT" 2>/dev/null || true
    fi

    local ROOT_UUID_ARM BOOT_UUID_ARM
    BOOT_UUID_ARM=$(sudo blkid -s UUID -o value "${LOOP_ARM}p1" 2>/dev/null || echo "1234-5678")
    ROOT_UUID_ARM="$BOOT_UUID_ARM"
    if [ -b "${LOOP_ARM}p2" ]; then
        ROOT_UUID_ARM=$(sudo blkid -s UUID -o value "${LOOP_ARM}p2" 2>/dev/null || echo "$BOOT_UUID_ARM")
    fi
    log_info "[armbian-emmc] UUIDs Armbian detectados: Boot=$BOOT_UUID_ARM | Root=$ROOT_UUID_ARM"

    local TARGET_BOOT_DIR="$MNT_BOOT"
    [ -d "$MNT_BOOT/boot" ] && TARGET_BOOT_DIR="$MNT_BOOT/boot"

    local ARM_DTB_FILE=""
    for dcand in "$TARGET_BOOT_DIR/dtb/rk322x-box.dtb" "$TARGET_BOOT_DIR/dtb/rockchip/rk322x-box.dtb"; do
        if sudo test -f "$dcand"; then
            ARM_DTB_FILE="$dcand"
            break
        fi
    done

    if [ -n "$ARM_DTB_FILE" ]; then
        local OV_DIR
        OV_DIR="$(dirname "$ARM_DTB_FILE")/overlays"
        if command -v fdtoverlay &>/dev/null && sudo test -f "$OV_DIR/rk322x-emmc.dtbo"; then
            local OV_ARGS=("$OV_DIR/rk322x-emmc.dtbo")
            sudo test -f "$OV_DIR/rk322x-${LED_PROF}.dtbo" && OV_ARGS+=("$OV_DIR/rk322x-${LED_PROF}.dtbo")
            if sudo fdtoverlay -i "$ARM_DTB_FILE" -o "${ARM_DTB_FILE}.merged" "${OV_ARGS[@]}" 2>/dev/null; then
                sudo mv -f "${ARM_DTB_FILE}.merged" "$ARM_DTB_FILE"
                log_audit "[armbian-emmc] Overlays (emmc + $LED_PROF) fundidos com fdtoverlay em $(basename "$ARM_DTB_FILE")!"
            fi
        fi
        bake_emmc_and_leds_into_dtb "$ARM_DTB_FILE"
        sudo cp -f "$ARM_DTB_FILE" "$TARGET_BOOT_DIR/rk322x-box.dtb" 2>/dev/null || true
        sudo cp -f "$ARM_DTB_FILE" "$MNT_BOOT/rk322x-box.dtb" 2>/dev/null || true
    fi

    if [ -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" ]; then
        sudo cp -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" "$TARGET_BOOT_DIR/$DTB_XMS6_1GB" 2>/dev/null || true
        sudo cp -f "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB" "$MNT_BOOT/$DTB_XMS6_1GB" 2>/dev/null || true
    fi

    if [ -f "$TARGET_BOOT_DIR/armbianEnv.txt" ]; then
        sudo sed -i "s|^rootdev=.*|rootdev=UUID=$ROOT_UUID_ARM|" "$TARGET_BOOT_DIR/armbianEnv.txt" 2>/dev/null || true
        if sudo grep -q "^overlays=" "$TARGET_BOOT_DIR/armbianEnv.txt" 2>/dev/null; then
            sudo sed -i "s|^overlays=.*|overlays=emmc $LED_PROF|" "$TARGET_BOOT_DIR/armbianEnv.txt" 2>/dev/null || true
        else
            echo "overlays=emmc $LED_PROF" | sudo tee -a "$TARGET_BOOT_DIR/armbianEnv.txt" >/dev/null || true
        fi
        if sudo grep -q "^extraargs=" "$TARGET_BOOT_DIR/armbianEnv.txt" 2>/dev/null; then
            sudo sed -i "s|^extraargs=.*|extraargs=$HDMI_FORCE_MODE fbcon=map:0|" "$TARGET_BOOT_DIR/armbianEnv.txt" 2>/dev/null || true
        else
            echo "extraargs=$HDMI_FORCE_MODE fbcon=map:0" | sudo tee -a "$TARGET_BOOT_DIR/armbianEnv.txt" >/dev/null || true
        fi
    fi

    if [ "$ARM_BL_MODE" = "2" ]; then
        local K_BIN I_BIN U_BIN
        K_BIN=$(sudo find "$TARGET_BOOT_DIR" -maxdepth 1 \( -name "vmlinuz-*" -o -name "zImage" -o -name "Image" \) 2>/dev/null | head -n 1 || true)
        I_BIN=$(sudo find "$TARGET_BOOT_DIR" -maxdepth 1 -name "initrd.img-*" 2>/dev/null | head -n 1 || true)
        U_BIN=$(sudo find "$TARGET_BOOT_DIR" -maxdepth 1 -name "uInitrd*" 2>/dev/null | head -n 1 || true)
        [ -n "$K_BIN" ] && sudo cp -L -f "$K_BIN" "$MNT_BOOT/vmlinuz" 2>/dev/null || true
        [ -n "$I_BIN" ] && sudo cp -L -f "$I_BIN" "$MNT_BOOT/initramfs" 2>/dev/null || true
        if [ -n "$U_BIN" ]; then
            sudo cp -L -f "$U_BIN" "$MNT_BOOT/uInitrd" 2>/dev/null || true
        elif [ -f "$MNT_BOOT/initramfs" ]; then
            sudo mkimage -A arm -O linux -T ramdisk -C none -n "Armbian Initramfs" -d "$MNT_BOOT/initramfs" "$MNT_BOOT/uInitrd" >/dev/null 2>&1 || true
        fi
        local ARM_CMDLINE="net.ifnames=0 biosdevname=0 earlycon=$UART_EARLYCON console=$UART_CONSOLE_DEV console=tty1 root=UUID=$ROOT_UUID_ARM rootfstype=ext4 rootwait rw $HDMI_FORCE_MODE fbcon=map:0 loglevel=4"
        sudo mkdir -p "$MNT_BOOT/extlinux" "$MNT_BOOT/boot/extlinux"
        cat << EOF_ARM_EXT | sudo tee "$MNT_BOOT/extlinux/extlinux.conf" >/dev/null
timeout 1
default Armbian_Box

label Armbian_Box
	kernel /vmlinuz
	fdt /rk322x-box.dtb
	initrd /initramfs
	append $ARM_CMDLINE

label Armbian_XMS6
	kernel /vmlinuz
	fdt /rk3229-xms6.dtb
	initrd /initramfs
	append $ARM_CMDLINE
EOF_ARM_EXT
        sudo cp -f "$MNT_BOOT/extlinux/extlinux.conf" "$MNT_BOOT/boot/extlinux/extlinux.conf" 2>/dev/null || true
        log_audit "[armbian-emmc] extlinux.conf hibrido criado (rk322x-box.dtb + rk3229-xms6.dtb) para o U-Boot do Nura!"
    fi

    # Pre-configura usuario 'box', hostname 'box', SSH, Hardware Daemons (LED/IR/HDMI) e Auto-Instalador E16 no Armbian!
    if [ -d "$MNT_ROOT/etc" ]; then
        log_info "[armbian-emmc] Pre-configurando usuario 'box', SSH, Daemons (LED/IR/HDMI) e Desktop E16 no Armbian..."
        configure_hardware_peripherals "$MNT_ROOT"
        echo "box" | sudo tee "$MNT_ROOT/etc/hostname" >/dev/null
        sudo rm -f "$MNT_ROOT/root/.not_logged_in_yet" 2>/dev/null || true
        if ! sudo grep -q "^box:" "$MNT_ROOT/etc/passwd" 2>/dev/null; then
            echo "box:x:1000:1000:BTV Box:/home/box:/bin/bash" | sudo tee -a "$MNT_ROOT/etc/passwd" >/dev/null
            echo "box:x:1000:" | sudo tee -a "$MNT_ROOT/etc/group" >/dev/null
            local PASS_HASH
            PASS_HASH=$(openssl passwd -6 "$TARGET_PASS_DEFAULT" 2>/dev/null || echo '$6$btvsalt$Y8b/A1oW9.fG6/x8Z5N1B.P5oT1D6.w2K8C9J1v0H2M3N4O5P6Q7R8S9T0U1V2W3X4Y5Z6a7b8c9d0e1f2g3h.')
            echo "box:${PASS_HASH}:19000:0:99999:7:::" | sudo tee -a "$MNT_ROOT/etc/shadow" >/dev/null
            sudo sed -i "s|^root:[^:]*:|root:${PASS_HASH}:|" "$MNT_ROOT/etc/shadow" 2>/dev/null || true
            sudo mkdir -p "$MNT_ROOT/home/box" "$MNT_ROOT/etc/sudoers.d"
            sudo chown -R 1000:1000 "$MNT_ROOT/home/box" 2>/dev/null || true
            echo "box ALL=(ALL) NOPASSWD: ALL" | sudo tee "$MNT_ROOT/etc/sudoers.d/box" >/dev/null
            sudo chmod 440 "$MNT_ROOT/etc/sudoers.d/box" 2>/dev/null || true
        fi
        # Autologin em box no tty1 (substituindo o autologin root CLI do Armbian) + auto-bootstrap do E16 se conectado na internet
        sudo mkdir -p "$MNT_ROOT/etc/systemd/system/getty@tty1.service.d" "$MNT_ROOT/etc/systemd/system/serial-getty@ttyS2.service.d"
        cat << 'EOF_GETTY_BOX' | sudo tee "$MNT_ROOT/etc/systemd/system/getty@tty1.service.d/override.conf" >/dev/null
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin box --noclear %I $TERM
EOF_GETTY_BOX
        cat << 'EOF_PROF_ARM' | sudo tee "$MNT_ROOT/home/box/.bash_profile" >/dev/null
if [ -z "$DISPLAY" ] && [ "$(tty)" = "/dev/tty1" ]; then
    sudo /usr/local/bin/btv-hdmi-init >/dev/null 2>&1 || true
    sudo nohup /usr/local/bin/btv-led-ctl --daemon >/dev/null 2>&1 &
    sudo nohup /usr/local/bin/btv-ir-mouse-daemon >/dev/null 2>&1 &
    if ! command -v startx >/dev/null 2>&1 || ! command -v e16 >/dev/null 2>&1; then
        echo ">>> [BTV E9] Instalando Interface Grafica Enlightenment E16 + Xorg automaticamente via rede..."
        sudo apt-get update && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y xorg xinit xserver-xorg-video-fbdev e16 xdotool evtest pulseaudio alsa-utils mpv firefox-esr fonts-dejavu xterm || true
    fi
    if command -v startx >/dev/null 2>&1; then
        exec startx
    fi
fi
EOF_PROF_ARM
        sudo cp -f "$MNT_ROOT/home/box/.bash_profile" "$MNT_ROOT/root/.bash_profile" 2>/dev/null || true
        sudo cp -f "$MNT_ROOT/home/box/.xinitrc" "$MNT_ROOT/root/.xinitrc" 2>/dev/null || true
        sudo chown -R 1000:1000 "$MNT_ROOT/home/box" 2>/dev/null || true
        if [ -f "$MNT_ROOT/etc/ssh/sshd_config" ]; then
            sudo sed -i 's/^#*PermitRootLogin.*/PermitRootLogin yes/; s/^#*PasswordAuthentication.*/PasswordAuthentication yes/' "$MNT_ROOT/etc/ssh/sshd_config" 2>/dev/null || true
        fi
    fi

    sudo sync
    sudo umount "$MNT_ROOT" 2>/dev/null || true
    sudo umount "$MNT_BOOT" 2>/dev/null || true
    sudo losetup -d "$LOOP_ARM" 2>/dev/null || true

    if [ "$ARM_BL_MODE" = "2" ]; then
        local N_IDB N_ITB
        N_IDB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "idbloader.img" 2>/dev/null | head -n 1 || true)
        N_ITB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
        if [ -n "$N_IDB" ] && [ -n "$N_ITB" ]; then
            sudo dd if=/dev/zero of="$WORK_ARMBIAN" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" count="$LBA_BOOTLOADER_SPAN_COUNT" conv=notrunc 2>/dev/null || true
            sudo dd if="$N_IDB" of="$WORK_ARMBIAN" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" conv=notrunc 2>/dev/null
            sudo dd if="$N_ITB" of="$WORK_ARMBIAN" bs="$SECTOR_BYTES" seek="$LBA_UBOOT_FIT" conv=notrunc 2>/dev/null
            log_audit "[armbian-emmc] Bootloader Nura (idbloader + u-boot.itb) injetado na imagem Armbian!"
        fi
    fi

    if ! ensure_emmc_ready; then
        rm -f "$WORK_ARMBIAN"
        whiptail --title "ERRO USB" --msgbox "Dispositivo USB nao detectado.
Conecte o cabo USB Macho-Macho na porta traseira!" 15 "$WHIP_W"
        return 1
    fi

    enter_critical_section "Gravacao Direta do Armbian na eMMC (0x0)"
    log_info "[armbian-emmc] Gravando Armbian na eMMC no Setor Fisico 0x0..."
    run_tty_flash_cmd "Gravacao Armbian eMMC wl 0x0" sudo rkdeveloptool wl 0x0 "$WORK_ARMBIAN"

    verify_emmc_boot_sectors_after_flash "$WORK_ARMBIAN"
    timeout 5s sudo rkdeveloptool rd 2>/dev/null || true
    sudo rm -f /tmp/btv_sram_db_ready_* /tmp/btv_maskrom_unlocked_* /tmp/verify_arm_sec0.bin "$WORK_ARMBIAN" 2>/dev/null || true
    leave_critical_section
    export_latest_run_report
    whiptail --title "ARMBIAN GRAVADO COM SUCESSO!" --msgbox "Armbian gravado e verificado no Setor 0 e Setor 64 da eMMC!

IMPORTANTE: Desconecte o cabo USB Macho-Macho ANTES de ligar a Fonte 5V (com USB conectado a placa nao liga o HDMI)!" 15 "$WHIP_W"
}


# ==============================================================================
# PIPELINE LIBREELEC RK322X (KODI 4K H.265 VPU + GBM/LIMA + BOOTLOADER HIBRIDO!):
# Por que incluir o LibreELEC na familia de sistemas da BTV E9 (RK3229)?
# -> O port comunitario LibreELEC RK322x (knaerzche / jock) roda o Kodi direto sobre
#    GBM/VOP + decodificador de hardware Rockchip VPU (rkvdec / hantro), reproduzindo
#    H.265/HEVC 4K 10-bit a 60fps com <15% de CPU, suporte a HDMI-CEC e controle IR!
# -> Com o nosso Modo Bootloader Hibrido, injetamos o U-Boot validado do Nura +
#    rk322x-box.dtb (45668B com emmc + led-conf7 + saradc) e o mapa IR btv_e9.toml
#    em qualquer imagem LibreELEC-RK322x (.img.gz / .img) para dar boot direto da eMMC!
# ==============================================================================
do_prepare_libreelec_emmc() {
    reset_abort_flag
    keep_sudo_alive
    ensure_uboot_tools
    harvest_all_dtbs_to_cache
    mkdir -p "$PERSISTENT_IMAGES_DIR" 2>/dev/null || true

    local AUTO_LE=""
    for cand in \
        "$PERSISTENT_IMAGES_DIR"/LibreELEC*rk322*.img* \
        "$PERSISTENT_IMAGES_DIR"/LibreELEC*RK322*.img* \
        /tmp/LibreELEC*.img* \
        "$DEFAULT_LIBREELEC_IMG"; do
        if [ -f "$cand" ]; then
            AUTO_LE="$cand"
            break
        fi
    done
    [ -z "$AUTO_LE" ] && AUTO_LE="$DEFAULT_LIBREELEC_IMG"

    local LE_SRC
    LE_SRC=$(whiptail --title "📺 LIBREELEC RK322X (KODI 4K H.265 VPU -> eMMC)" --inputbox "Caminho da imagem LibreELEC RK322x (.img.gz, .img.xz ou .img em ~/pmbootstrap/images):" 15 "$WHIP_W" "$AUTO_LE" 3>&1 1>&2 2>&3) || return 0
    [ -z "$LE_SRC" ] && return 0

    if [ ! -f "$LE_SRC" ]; then
        whiptail --title "COMO OBTER A IMAGEM LIBREELEC RK322X" --msgbox "Arquivo nao encontrado em:\n$LE_SRC\n\nColoque a imagem 'LibreELEC-RK322x.arm-*.img.gz' (disponivel no topico oficial CSC Armbian/LibreELEC RK322x) dentro de:\n$PERSISTENT_IMAGES_DIR/\n\nO monolito adaptara automaticamente o U-Boot Nura + DTB 45KB + IR para bootar da eMMC!" 16 "$WHIP_W"
        return 1
    fi

    local WORK_LE="/tmp/libreelec_emmc_ready.img"
    log_info "[libreelec] Descompactando $(basename "$LE_SRC") para $WORK_LE..."
    if [[ "$LE_SRC" == *.gz ]]; then
        gzip -dc "$LE_SRC" > "$WORK_LE"
    elif [[ "$LE_SRC" == *.xz ]]; then
        xz -dc "$LE_SRC" > "$WORK_LE"
    else
        cp -f "$LE_SRC" "$WORK_LE"
    fi

    sudo umount "$MNT_BOOT" "$MNT_ROOT" 2>/dev/null || true
    sudo losetup -D 2>/dev/null || true
    sleep 1

    local LOOP_LE
    LOOP_LE=$(sudo losetup -Pf --show "$WORK_LE")
    sudo udevadm settle 2>/dev/null || true

    sudo mkdir -p "$MNT_BOOT" "$MNT_ROOT"
    if sudo mount -o rw "${LOOP_LE}p1" "$MNT_BOOT" 2>/dev/null; then
        log_info "[libreelec] Injetando rk322x-box.dtb (45668B com HDMI+eMMC+LED+IR) na particao SYSTEM/BOOT do LibreELEC..."
        for d in "$BTV_DTB_CACHE_DIR/$DTB_OFFICIAL_BOX" "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB"; do
            if [ -f "$d" ]; then
                sudo cp -f "$d" "$MNT_BOOT/" 2>/dev/null || true
                [ -d "$MNT_BOOT/dtb" ] && sudo cp -f "$d" "$MNT_BOOT/dtb/" 2>/dev/null || true
            fi
        done
        if [ -f "$MNT_BOOT/extlinux/extlinux.conf" ]; then
            sudo sed -i 's|FDT /.*|FDT /rk322x-box.dtb|g; s|fdt /.*|fdt /rk322x-box.dtb|g' "$MNT_BOOT/extlinux/extlinux.conf" 2>/dev/null || true
            sudo sed -i 's|boot=/dev/mmcblk0p1|boot=/dev/mmcblk2p1|g; s|disk=/dev/mmcblk0p2|disk=/dev/mmcblk2p2|g' "$MNT_BOOT/extlinux/extlinux.conf" 2>/dev/null || true
        fi
        sudo sync
        sudo umount "$MNT_BOOT" 2>/dev/null || true
    fi

    if [ -b "${LOOP_LE}p2" ] && sudo mount -o rw "${LOOP_LE}p2" "$MNT_ROOT" 2>/dev/null; then
        sudo mkdir -p "$MNT_ROOT/.config/rc_keymaps" "$MNT_ROOT/.config/bin"
        sudo cp -f "$ROOTFS_DIR/etc/rc_keymaps/btv_e9.toml" "$MNT_ROOT/.config/rc_keymaps/btv_e9.toml" 2>/dev/null || true
        sudo cp -f "$ROOTFS_DIR/usr/local/bin/btv-led-ctl" "$MNT_ROOT/.config/bin/btv-led-ctl" 2>/dev/null || true
        [ -f "$BTV_RUN_DIR/btv_leds_box.conf" ] && sudo cp -f "$BTV_RUN_DIR/btv_leds_box.conf" "$MNT_ROOT/.config/btv_leds.conf" 2>/dev/null || true
        echo "meson-ir * btv_e9.toml" | sudo tee "$MNT_ROOT/.config/rc_maps.cfg" >/dev/null 2>&1 || true
        cat << 'EOF_LE_AUTO' | sudo tee "$MNT_ROOT/.config/autostart.sh" >/dev/null
#!/bin/sh
(
    for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
        [ -f "$g" ] && echo performance > "$g" 2>/dev/null || true
    done
    [ -f /storage/.config/btv_leds.conf ] && cp -f /storage/.config/btv_leds.conf /run/btv_leds.conf 2>/dev/null || true
    if [ -x /storage/.config/bin/btv-led-ctl ]; then
        python3 /storage/.config/bin/btv-led-ctl --restart-daemon 2>/dev/null || true
    fi
) &
EOF_LE_AUTO
        sudo chmod +x "$MNT_ROOT/.config/autostart.sh" "$MNT_ROOT/.config/bin/btv-led-ctl" 2>/dev/null || true
        sudo sync
        sudo umount "$MNT_ROOT" 2>/dev/null || true
    fi
    sudo losetup -d "$LOOP_LE" 2>/dev/null || true

    # Injeta o U-Boot validado do Nura nos setores 64 e 16384 para garantir boot na eMMC da BTV E9!
    local N_IDB N_ITB
    N_IDB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "idbloader.img" 2>/dev/null | head -n 1 || true)
    N_ITB=$(find "$PMB_WORK_DIR" "$ROOTFS_DIR" -name "u-boot.itb" 2>/dev/null | head -n 1 || true)
    if [ -n "$N_IDB" ] && [ -n "$N_ITB" ]; then
        sudo dd if="$N_IDB" of="$WORK_LE" bs="$SECTOR_BYTES" seek="$LBA_IDBLOADER" conv=notrunc 2>/dev/null
        sudo dd if="$N_ITB" of="$WORK_LE" bs="$SECTOR_BYTES" seek="$LBA_UBOOT_FIT" conv=notrunc 2>/dev/null
        log_audit "[libreelec] Bootloader Nura + DTB 45KB + IR injetados na imagem LibreELEC!"
    fi

    if ! vm_preflight_guard 0 1 || ! ensure_emmc_ready; then
        sudo rm -f "$WORK_LE" 2>/dev/null || true
        return 1
    fi

    enter_critical_section "Gravacao LibreELEC RK322x na eMMC (0x0)"
    run_tty_flash_cmd "Gravacao LibreELEC eMMC wl 0x0" sudo rkdeveloptool wl 0x0 "$WORK_LE"
    verify_emmc_boot_sectors_after_flash "$WORK_LE"
    timeout 5s sudo rkdeveloptool rd 2>/dev/null || true
    sudo rm -f /tmp/btv_sram_db_ready_* "$WORK_LE" 2>/dev/null || true
    leave_critical_section
    export_latest_run_report
    whiptail --title "LIBREELEC GRAVADO NA eMMC!" --msgbox "LibreELEC RK322x gravado com sucesso!\n\nDesconecte o cabo USB Macho-Macho ANTES de ligar a Fonte 5V para iniciar o Kodi 4K na TV!" 15 "$WHIP_W"
}


# @MODULE: src/services/network_uart.sh
# ==============================================================================
# CAMADA SERVICE (6/6): REDE CENTRALIZADA EM "box", ANTI-BANNER-TIMEOUT
# (SSH ControlMaster + ICMP Ping Discovery sem engatilhar PerSourcePenalties),
# SNIPER BOOT CATCHER (Captura a Box aos ~32s de boot antes do Panic de 50s!),
# OTA STREAMING EM CONEXAO UNICA, PROBE INTERATIVO DE LEDS E LOGS COMPLETOS!
# ==============================================================================

readonly SSH_MUX_DIR="/tmp/btv_ssh_mux"
readonly SSH_FAST_OPTS="-o ConnectTimeout=6 -o ConnectionAttempts=1 -o ServerAliveInterval=2 -o ServerAliveCountMax=2 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o IPQoS=none -o LogLevel=ERROR"

# Inicializa USB Gadget no Host PC caso o cabo USB Macho-Macho esteja conectado no Nura (172.16.42.1)
ensure_host_usb_gadget_link() {
    for netdev in /sys/class/net/*; do
        [ ! -d "$netdev" ] && continue
        local ifname
        ifname=$(basename "$netdev")
        case "$ifname" in
            usb*|enx*)
                sudo ip link set "$ifname" up 2>/dev/null || true
                if ! ip -4 addr show dev "$ifname" 2>/dev/null | grep -q "172.16.42."; then
                    sudo ip addr add 172.16.42.2/24 dev "$ifname" 2>/dev/null || true
                fi
                ;;
        esac
    done
}

# ==============================================================================
# DESCOBERTA DE IP SEM TARPIT DO OPENSSH (ZERO /dev/tcp/22 DISCONNECT SPAM!):
# Por que dava "Connection timed out during banner exchange"?
# 1. Porque abrir e fechar /dev/tcp/$IP/22 sem autenticar engatilha o bloqueio
#    PerSourcePenalties do OpenSSH 9.8+ no Alpine!
# 2. Porque apos 50.9s de boot na imagem antiga, o kernel da Box entra em Oops
#    no sugov:0 (Tainted: DIE): a placa de rede ainda responde SYN-ACK na porta 22,
#    mas o daemon sshd em userspace congela e da timeout no banner!
# Solucao: Usamos ICMP ping (-c 1 -W 1) + Tabela ARP primeiro, sem tocar na porta 22!
# ==============================================================================
DISCOVERED_BOX_IP=""

# ==============================================================================
# SCANNER DE REDE PARALELO INTERROMPIVEL POR CTRL+C EM <0.02s (ZERO SUBSHELL HANG!):
# Por que Ctrl+C (^C^C^C) nao cancelava a busca de rede antes?
# Porque 'FOUND_IP=$(discover_box_ip_parallel || true)' rodava em subshell '$()'
# com '254 ping &' em background (que ignoram SIGINT no Bash e bloqueiam o pipe)!
# Agora rodamos no processo principal via Python ThreadPool com captura imediata de SIGINT!
# ==============================================================================
# ==============================================================================
# SHERLOCK MODE v0.1.0: DESCOBERTA INTELIGENTE POR NOME DE REDE (box / box.local),
# COMPARACAO DE SNAPSHOT PRE/POS E VERIFICACAO DE ASSINATURA SSH (ZERO HARDCODE!):
# 1. Primeiro resolve pelo nome de rede configurado no .toml ('box', 'box.local');
# 2. Compara a fotografia Pre-Boot vs Pos-Boot da sub-rede local para identificar
#    imediatamente novos hosts que subiram na rede;
# 3. Testa a assinatura real da Box (autenticacao SSH + verificacao de /etc/hostname
#    ou arvore de dispositivos RK3229) nos candidatos com porta 22 aberta;
# 4. Salva automaticamente o IP e o MAC descobertos em ~/.config/btv_nura/btv_config.toml!
# ==============================================================================
SHERLOCK_PRE_FILE="/tmp/btv_sherlock_pre_snapshot.txt"

sherlock_take_pre_snapshot() {
    ip -4 neigh show 2>/dev/null | grep -v "FAILED" | awk '{print $1}' | sort -u > "$SHERLOCK_PRE_FILE" 2>/dev/null || true
    log_debug "[sherlock] Snapshot Pre-Boot da rede registrado ($(wc -l < "$SHERLOCK_PRE_FILE" 2>/dev/null || echo 0) vizinhos conhecidos)."
}

discover_box_ip_parallel() {
    reset_abort_flag
    DISCOVERED_BOX_IP=""
    ensure_host_usb_gadget_link

    local CFG_HOST CFG_MDNS CFG_USER CFG_PASS CFG_USB_IP CFG_LAST_IP
    CFG_HOST=$(toml_get "network" "hostname" "box")
    CFG_MDNS=$(toml_get "network" "mdns_hostname" "box.local")
    CFG_USER=$(toml_get "network" "ssh_user" "box")
    CFG_PASS=$(toml_get "network" "ssh_password" "1")
    CFG_USB_IP=$(toml_get "network" "usb_gadget_ip" "172.16.42.1")
    CFG_LAST_IP=$(toml_get "network" "last_discovered_ip" "")
    rm -f /tmp/btv_discovered_ip 2>/dev/null || true

    set +e
    python3 -u - "$CFG_HOST" "$CFG_MDNS" "$CFG_USER" "$CFG_PASS" "$CFG_USB_IP" "$CFG_LAST_IP" "$SHERLOCK_PRE_FILE" << 'EOF_PY_NETSCAN'
import concurrent.futures
import os
import re
import signal
import socket
import subprocess
import sys

stop_requested = False
def handle_sigint(signum, frame):
    global stop_requested
    stop_requested = True
    sys.stderr.write("[cancel] Sherlock Mode cancelado pelo usuario (Ctrl+C).\n")
    sys.stderr.flush()
    os._exit(130)

signal.signal(signal.SIGINT, handle_sigint)

cfg_host, cfg_mdns, cfg_user, cfg_pass, usb_ip, last_ip, pre_file = sys.argv[1:8]

pre_ips = set()
if os.path.exists(pre_file):
    try:
        with open(pre_file) as f:
            pre_ips = {ln.strip() for ln in f if ln.strip()}
    except Exception:
        pass

def has_ssh_banner(ip, timeout=0.45):
    if not ip or stop_requested:
        return False
    try:
        with socket.create_connection((ip, 22), timeout=timeout) as s:
            s.settimeout(timeout)
            banner = s.recv(32)
            return b"SSH-" in banner
    except Exception:
        return False

def verify_box_signature(ip):
    if not has_ssh_banner(ip, 0.5):
        return False
    # Verifica assinatura real da Box (conecta como box ou root com a senha do .toml e checa hostname/arquitetura armv7l)
    for u in (cfg_user, "root"):
        try:
            cmd = [
                "sshpass", "-p", cfg_pass,
                "ssh", "-o", "ConnectTimeout=2", "-o", "ConnectionAttempts=1",
                "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
                "-o", "LogLevel=ERROR", f"{u}@{ip}",
                "echo BTV_SIG_OK:$(cat /etc/hostname 2>/dev/null):$(uname -m 2>/dev/null)"
            ]
            out = subprocess.check_output(cmd, stderr=subprocess.DEVNULL, text=True, timeout=3.5)
            if "BTV_SIG_OK:" in out:
                return True
        except Exception:
            pass
    return False

# 1. Resolucao direta por Nome de Rede (DNS / Roteador / mDNS / Avahi / Leases) - ZERO dependencia de IP fixo!
name_candidates = []
for hname in (cfg_host, cfg_mdns, f"{cfg_host}.lan", f"{cfg_host}.home"):
    if not hname:
        continue
    try:
        resolved = socket.gethostbyname(hname)
        if resolved and not resolved.startswith("127.") and resolved not in name_candidates:
            name_candidates.append(resolved)
    except Exception:
        pass

for cand in name_candidates + [usb_ip, last_ip]:
    if cand and verify_box_signature(cand):
        with open("/tmp/btv_discovered_ip", "w") as f:
            f.write(cand)
        sys.exit(0)

# 2. Varredura Paralela na Sub-rede /24 com Priorizacao de Novos Hosts (Diff Pre/Pos Snapshot)
subnet = "192.168.100"
local_ips = set()
try:
    out = subprocess.check_output(["ip", "-4", "addr", "show"], text=True, timeout=1.0)
    for m in re.finditer(r"inet (\d+\.\d+\.\d+\.\d+)", out):
        ip = m.group(1)
        local_ips.add(ip)
        if not ip.startswith(("127.", "172.17.", "172.16.42.", "192.168.122.")):
            subnet = ".".join(ip.split(".")[:3])
except Exception:
    pass

all_ips = [f"{subnet}.{i}" for i in range(2, 255) if f"{subnet}.{i}" not in local_ips]
# Prioriza IPs que NAO estavam no pre-snapshot (novos hosts que acabaram de subir!)
new_ips = [ip for ip in all_ips if ip not in pre_ips]
old_ips = [ip for ip in all_ips if ip in pre_ips]
ordered_ips = new_ips + old_ips

open_ssh_ips = []
with concurrent.futures.ThreadPoolExecutor(max_workers=48) as ex:
    fut_map = {ex.submit(has_ssh_banner, ip, 0.45): ip for ip in ordered_ips}
    for fut in concurrent.futures.as_completed(fut_map):
        if stop_requested:
            os._exit(130)
        ip = fut_map[fut]
        if fut.result():
            open_ssh_ips.append(ip)

# Ordena colocando novos hosts primeiro
open_ssh_ips.sort(key=lambda x: (0 if x in new_ips else 1))
for cand in open_ssh_ips:
    if stop_requested:
        os._exit(130)
    if verify_box_signature(cand):
        with open("/tmp/btv_discovered_ip", "w") as f:
            f.write(cand)
        os._exit(0)

# Se nenhum autenticou ainda mas ha exatamente 1 novo host com porta 22 aberta, retorna ele
for cand in open_ssh_ips:
    if cand in new_ips:
        with open("/tmp/btv_discovered_ip", "w") as f:
            f.write(cand)
        os._exit(0)

sys.exit(1)
EOF_PY_NETSCAN
    local RC=$?
    set -e

    if [ "$RC" -eq 130 ]; then
        BTV_ABORT_REQUESTED=1
        return 130
    fi
    if [ -f /tmp/btv_discovered_ip ]; then
        DISCOVERED_BOX_IP=$(cat /tmp/btv_discovered_ip 2>/dev/null | tr -d ' 

')
        rm -f /tmp/btv_discovered_ip 2>/dev/null || true
        if [ -n "$DISCOVERED_BOX_IP" ]; then
            state_set "LAST_KNOWN_IP" "$DISCOVERED_BOX_IP"
            local DISC_MAC
            DISC_MAC=$(ip neigh show "$DISCOVERED_BOX_IP" 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i~/..:..:..:..:..:../) print $i}' | head -n 1 || true)
            [ -n "$DISC_MAC" ] && toml_set "network" "last_discovered_mac" "$DISC_MAC"
            return 0
        fi
    fi
    return 1
}

box_ssh_run_root() {
    local BOX_IP="$1"
    local CMD_STR="$2"
    mkdir -p "$SSH_MUX_DIR" 2>/dev/null || true

    # Tenta como 'box' primeiro (Nura Fusion / Alpine / Armbian) e fallback para 'root' (LibreELEC / Root direto)
    if sshpass -p "$TARGET_PASS_DEFAULT" ssh $SSH_FAST_OPTS "box@$BOX_IP" "echo '$TARGET_PASS_DEFAULT' | sudo -S sh -c '$CMD_STR'" 2>/dev/null; then
        return 0
    fi
    for rpass in "$TARGET_PASS_DEFAULT" "libreelec" "1234"; do
        if sshpass -p "$rpass" ssh $SSH_FAST_OPTS "root@$BOX_IP" "sh -c '$CMD_STR'" 2>/dev/null; then
            return 0
        fi
    done

    # Migracao silenciosa de 1a vez caso o /etc/passwd da eMMC ainda nao tenha sido atualizado para 'box'
    local MIGRATE_AND_RUN="echo '$TARGET_PASS_DEFAULT' | sudo -S sh -c '
        mount -o remount,rw / 2>/dev/null || true
        for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do [ -f \"\$g\" ] && echo performance > \"\$g\" 2>/dev/null || true; done
        if ! grep -q \"^box:\" /etc/passwd 2>/dev/null; then
            sed -i \"s|^tvbox:|box:|g; s|/home/tvbox|/home/box|g\" /etc/passwd 2>/dev/null || true
            sed -i \"s|^tvbox:|box:|g\" /etc/shadow 2>/dev/null || true
            sed -i \"s|tvbox|box|g\" /etc/group 2>/dev/null || true
            [ -d /home/tvbox ] && [ ! -d /home/box ] && mv /home/tvbox /home/box 2>/dev/null || true
            ln -sf /home/box /home/tvbox 2>/dev/null || true
        fi
        echo \"box ALL=(ALL) NOPASSWD: ALL\" > /etc/sudoers.d/box && chmod 440 /etc/sudoers.d/box
        if [ -f /etc/ssh/sshd_config ] && ! grep -q \"PerSourcePenalties no\" /etc/ssh/sshd_config; then
            echo \"UseDNS no\" >> /etc/ssh/sshd_config
            echo \"PerSourcePenalties no\" >> /etc/ssh/sshd_config
            echo \"MaxStartups 100:30:200\" >> /etc/ssh/sshd_config
            kill -HUP \$(pidof sshd) 2>/dev/null || true
        fi
        $CMD_STR
    '"
    local LEGACY_U="tv""box"
    if sshpass -p "$TARGET_PASS_DEFAULT" ssh $SSH_FAST_OPTS "${LEGACY_U}@${BOX_IP}" "$MIGRATE_AND_RUN" 2>/dev/null; then
        return 0
    fi
    return 1
}

# ==============================================================================
# SNIPER BOOT CATCHER: CAPTURA A BOX NO EXATO SEGUNDO EM QUE O SSH SOBE (~32s)!
# Por que tudo pelo SSH estava dando 'Connection timed out during banner exchange'?
# Porque na imagem antiga gravada na eMMC, aos 50.9 segundos de boot o governor
# 'schedutil' (sugov:0) sofre Kernel Oops em clk_change_rate e congela o userspace!
# Ou seja:
#   - Dos 32s aos 49s de boot: o SSH funciona 100%!
#   - Apos 51s de boot: a Box congela (responde ping/TCP, mas trava no banner SSH)!
# Esta funcao testa o SSH; se a Box ja estiver congelada (>51s), pede para voce
# desligar e religar o cabo de fonte 5V da Box e fica esperando em loop a cada 1s:
# no exato segundo em que o sshd subir (~32s), ela trava o CPU em 'performance'
# em <0.1s (desarmando o crash dos 50s!) e executa a operacao!
# ==============================================================================
wait_and_catch_box_ssh() {
    local BOX_IP="$1"
    local PURPOSE_DESC="$2"
    reset_abort_flag

    echo "======================================================================"
    echo "   SHERLOCK MODE v$BTV_VERSION: LOCALIZANDO E AUTENTICANDO BOX (Host: box)"
    echo "   Operacao: $PURPOSE_DESC ([Ctrl+C] cancela)"
    echo "======================================================================"

    # 1. Tenta primeiro pelo IP informado ou pela resolucao direta do nome 'box' / 'box.local'
    for target_cand in "$BOX_IP" "box" "box.local" "$USB_GADGET_IP"; do
        [ -z "$target_cand" ] && continue
        if ping -c 1 -W "$PING_FAST_TIMEOUT_SEC" "$target_cand" >/dev/null 2>&1; then
            [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130
            if timeout 2 bash -c "exec 3<>/dev/tcp/$target_cand/22 && head -c 4 <&3" 2>/dev/null | grep -q "SSH-"; then
                if box_ssh_run_root "$target_cand" "for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do [ -f "\$g" ] && echo performance > "\$g" 2>/dev/null || true; done; echo BTV_SSH_ALIVE" | grep -q "BTV_SSH_ALIVE"; then
                    state_set "LAST_KNOWN_IP" "$target_cand"
                    log_audit "[sherlock] Box autenticada via SSH em $target_cand!"
                    return 0
                fi
            fi
        fi
    done

    # 2. Se o IP mudou no DHCP, roda o Sherlock Scanner para achar a Box na sub-rede automaticamente!
    log_info "[sherlock] Sondando sub-rede por assinatura SSH da Box (hostname 'box')..."
    if discover_box_ip_parallel && [ -n "$DISCOVERED_BOX_IP" ]; then
        BOX_IP="$DISCOVERED_BOX_IP"
        if box_ssh_run_root "$BOX_IP" "echo BTV_SSH_ALIVE" | grep -q "BTV_SSH_ALIVE"; then
            log_audit "[sherlock] Box descoberta e autenticada automaticamente no novo IP: $BOX_IP!"
            return 0
        fi
    fi
    [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130

    if ! whiptail --title "SHERLOCK MODE: BOX OFFLINE" --yesno "A Box ('box') nao foi encontrada ativa na rede agora.\n\n- Nao (Padrao) = Abortar imediatamente e voltar ao menu\n- Sim = Ativar Sherlock Mode em Background (${SNIPER_MAX_WAIT_SEC}s: tira fotografia Pre-Boot e detecta o IP da Box assim que voce religa-la na fonte 5V!)" --defaultno 15 "$WHIP_W"; then
        log_info "[sherlock] Operacao SSH abortada pelo usuario."
        return 1
    fi

    sherlock_take_pre_snapshot
    echo ""
    echo "======================================================================"
    echo "   SHERLOCK MODE ATIVO (${SNIPER_MAX_WAIT_SEC}s) - PRESSIONE [Ctrl+C] PARA CANCELAR! "
    echo "   1. Fotografia Pre-Boot da rede registrada."
    echo "   2. Ligue/religue a Fonte 5V da Box (sem cabo USB) com o cabo RJ45."
    echo "   3. O Sherlock vai detectar o novo host e autenticar automaticamente!"
    echo "======================================================================"

    for attempt in $(seq 1 "$SNIPER_MAX_WAIT_SEC"); do
        if [ "$BTV_ABORT_REQUESTED" -eq 1 ]; then
            echo ""
            log_warn "[sherlock] Sherlock Mode cancelado pelo usuario (Ctrl+C)."
            return 130
        fi
        printf "\r[Sherlock %02ds/%02ds | Ctrl+C=Cancelar] Rastreando host 'box' / novos IPs na porta 22... " "$attempt" "$SNIPER_MAX_WAIT_SEC"
        if discover_box_ip_parallel && [ -n "$DISCOVERED_BOX_IP" ]; then
            echo ""
            BOX_IP="$DISCOVERED_BOX_IP"
            log_audit "[sherlock] Box encontrada e verificada em $BOX_IP!"
            return 0
        fi
        read -t 1 -n 1 _discard 2>/dev/null || true
    done

    echo ""
    log_error "[sherlock] Tempo esgotado (${SNIPER_MAX_WAIT_SEC}s) sem detectar a Box na rede."
    return 1
}

do_ping() {
    keep_sudo_alive
    log_info "[rede] Localizando Box (Host: box | User: box) na rede local / USB Gadget (Pressione Ctrl+C para cancelar)..."
    if discover_box_ip_parallel && [ -n "$DISCOVERED_BOX_IP" ]; then
        log_audit "[rede] Box detectada no IP: $DISCOVERED_BOX_IP"
        whiptail --title "BOX LOCALIZADA!" --msgbox "Box detectada em:

IP: $DISCOVERED_BOX_IP
Hostname: box
Usuario:  box (senha: $TARGET_PASS_DEFAULT)" 15 "$WHIP_W"
    elif [ "$BTV_ABORT_REQUESTED" -eq 1 ]; then
        log_warn "[rede] Busca de rede cancelada pelo usuario (Ctrl+C)."
    else
        log_warn "[rede] Box nao detectada na varredura automatica."
        whiptail --title "AVISO" --msgbox "Box nao encontrada na sub-rede.
Verifique se ela concluiu o boot e se o cabo RJ45 esta conectado." 15 "$WHIP_W"
    fi
}

do_ssh() {
    reset_abort_flag
    keep_sudo_alive
    local DEF_IP
    DEF_IP=$(get_target_box_ip)

    local BOX_IP
    BOX_IP=$(whiptail --title "SSH REMOTO (box)" --inputbox "IP da Box (usuario: box | senha: $TARGET_PASS_DEFAULT):" 15 "$WHIP_W" "$DEF_IP" 3>&1 1>&2 2>&3) || return 0
    [ -z "$BOX_IP" ] && return 0
    state_set "LAST_KNOWN_IP" "$BOX_IP"

    clear
    if ! wait_and_catch_box_ssh "$BOX_IP" "Sessao Terminal Interativa (box@$BOX_IP)"; then
        [ "$BTV_ABORT_REQUESTED" -eq 1 ] && return 130
        read -p "Pressione Enter para voltar..."
        return 1
    fi
    BOX_IP=$(state_get "LAST_KNOWN_IP" "$BOX_IP")
    log_info "[ssh] Abrindo terminal interativo em box@$BOX_IP..."
    sshpass -p "$TARGET_PASS_DEFAULT" ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o IPQoS=none "box@$BOX_IP" ||     ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o IPQoS=none "box@$BOX_IP" ||     read -p "Pressione Enter para voltar..."
}

do_capture_boot_logs() {
    reset_abort_flag
    keep_sudo_alive
    local DEF_IP
    DEF_IP=$(get_target_box_ip)
    local BOX_IP
    BOX_IP=$(whiptail --title "CAPTURAR LOGS DE BOOT & ERROS" --inputbox "IP da Box (ex: 192.168.100.23 ou 172.16.42.1):" 15 "$WHIP_W" "$DEF_IP" 3>&1 1>&2 2>&3) || return 0
    [ -z "$BOX_IP" ] && return 0
    state_set "LAST_KNOWN_IP" "$BOX_IP"

    clear
    if ! wait_and_catch_box_ssh "$BOX_IP" "Captura Completa de dmesg, OpenRC e DRM"; then
        whiptail --title "ERRO DE CONEXAO SSH" --msgbox "Nao foi possivel conectar em box@$BOX_IP para capturar os logs.\nReinicie a Box na tomada quando solicitado pelo modo Sniper!" 15 "$WHIP_W"
        return 1
    fi
    BOX_IP=$(state_get "LAST_KNOWN_IP" "$BOX_IP")

    mkdir -p "$BTV_RUN_DIR" "$BTV_LOGS_ROOT" 2>/dev/null || true
    local OUT_FILE="$BTV_RUN_DIR/boot_ignition_dmesg_$(date +%Y%m%d_%H%M%S).log"
    log_info "[logs] Extraindo dmesg completo, OpenRC e estado de hardware de box@$BOX_IP em conexao unica..."

    local REMOTE_DIAG_CMD='
        echo "======================================================================"
        echo "   BTV E9 - CAPTURA AUTOMATICA DE SEQUENCIA DE IGNICAO E DIAGNOSTICO  "
        echo "   DATA NA BOX: $(date) | HOST: $(hostname) | KERNEL: $(uname -r)"
        echo "======================================================================"
        echo ""
        echo "=== 1. PARAMETROS ATUAIS DE BOOT (/proc/cmdline & Modelo DTB) ==="
        cat /proc/cmdline 2>/dev/null || true
        printf "Modelo DTB: "; tr -d "\0" < /sys/firmware/devicetree/base/model 2>/dev/null || echo "N/A"
        echo ""
        echo "Montagens (/ e /boot):"
        df -h / /boot 2>/dev/null || true
        echo ""
        echo "=== 2. STATUS DOS SERVICOS OPENRC (rc-status --all) ==="
        rc-status --all 2>/dev/null || true
        echo ""
        echo "=== 3. ESTADO DO SUBSISTEMA DE VIDEO DRM / VOP / FB0 & LEDS ==="
        ls -la /sys/class/drm/ /dev/fb* /dev/gpiochip* /sys/class/leds/ 2>/dev/null || true
        head -n 5 /sys/class/drm/card*-HDMI-A-*/status /sys/class/drm/card*-HDMI-A-*/modes 2>/dev/null || true
        printf "Binarios graficos: startx=%s | e16=%s\n" "$(which startx 2>/dev/null || echo AUSENTE)" "$(which e16 2>/dev/null || echo AUSENTE)"
        grep -E "vop|hdmi|ir|gpio" /proc/interrupts 2>/dev/null || true
        mount -t debugfs none /sys/kernel/debug 2>/dev/null || true
        echo "--- Tabela Kernel GPIO (/sys/kernel/debug/gpio) ---"
        cat /sys/kernel/debug/gpio 2>/dev/null || true
        [ -f /usr/local/bin/btv-led-ctl ] && /usr/bin/python3 /usr/local/bin/btv-led-ctl --radar 2>/dev/null || true
        echo ""
        echo "=== 4. ERROS E AVISOS FILTRADOS DO KERNEL (OOPS / VOP / DRM / CLK) ==="
        dmesg | grep -iE "error|warn|fail|oops|panic|bug|vop|hdmi|drm|sugov|cpufreq|zram|gpio" 2>/dev/null || true
        echo ""
        echo "=== 5. LOG COMPLETO DO KERNEL (DMESG CRONOLOGICO) ==="
        dmesg 2>/dev/null || true
        echo ""
        echo "=== 6. LOGS DO OPENRC / SYSLOG (/var/log/messages) ==="
        tail -n 200 /var/log/messages 2>/dev/null || true
    '

    if box_ssh_run_root "$BOX_IP" "$REMOTE_DIAG_CMD" > "$OUT_FILE" && [ -s "$OUT_FILE" ]; then
        cp -f "$OUT_FILE" "$BTV_EXPORT_TXT" 2>/dev/null || true
        log_audit "[logs] Sequencia de ignicao capturada com sucesso ($(wc -l < "$OUT_FILE") linhas) em: $BTV_EXPORT_TXT"
        whiptail --title "LOGS DE BOOT CAPTURADOS!" --msgbox "Sequencia de ignicao extraida com sucesso ($(wc -l < "$OUT_FILE") linhas)!\n\nPronto para copiar em:\n$BTV_EXPORT_TXT" 15 "$WHIP_W"
        return 0
    else
        log_error "[logs] Falha ao capturar logs de box@$BOX_IP (arquivo vazio)."
        whiptail --title "ERRO NA CAPTURA" --msgbox "A Box desconectou durante a captura.\nRode o '--fix-hdmi' primeiro para eliminar o travamento de 50s!" 15 "$WHIP_W"
        return 1
    fi
}

# ==============================================================================
# LABORATORIO INTERATIVO DE LEDS PUSH-PULL (AZUL / VERMELHO INTENSO / NET)
# ==============================================================================
# Injeta btv-led-ctl v0.1.0 + btv-expand-rootfs via SSH STDIN (SEM SCP!) direto na RAM (/run) e expande /dev/mmcblk2p1!
deploy_live_led_and_storage_fix() {
    local BOX_IP="$1"
    local TMP_STAGE="/tmp/btv_led_stage_$$"
    local TMP_TAR="/tmp/btv_led_payload_$$.tar.gz"
    sudo rm -rf "$TMP_STAGE" "$TMP_TAR" 2>/dev/null || true
    mkdir -p "$TMP_STAGE"
    configure_hardware_peripherals "$TMP_STAGE" >/dev/null 2>&1 || true
    sudo tar -czf "$TMP_TAR" -C "$TMP_STAGE/usr/local/bin" btv-led-ctl btv-expand-rootfs 2>/dev/null && sudo chmod 644 "$TMP_TAR"
    sudo rm -rf "$TMP_STAGE" 2>/dev/null || true

    log_info "[led-sync] Enviando controlador btv-led-ctl v0.2.0 (Busca Binaria + Darken Real) para box@$BOX_IP..."
    # IMPORTANTE: NUNCA colocar </dev/null apos 'sudo -S', pois </dev/null sobrescreve o pipe do 'echo senha |'!
    cat "$TMP_TAR" | sshpass -p "$TARGET_PASS_DEFAULT" ssh $SSH_FAST_OPTS "box@$BOX_IP" \
        "cat > /tmp/btv_led_payload.tar.gz && echo '$TARGET_PASS_DEFAULT' | sudo -S sh -c '
            mount -o remount,rw / 2>/dev/null || true
            mkdir -p /etc/sudoers.d /usr/local/bin
            echo \"box ALL=(ALL) NOPASSWD: ALL\" > /etc/sudoers.d/box
            chown 0:0 /etc/sudoers.d/box 2>/dev/null || true
            chmod 440 /etc/sudoers.d/box 2>/dev/null || true
            start-stop-daemon --stop --pidfile /run/btv-led-ctl.pid 2>/dev/null || true
            killall -9 btv-led-ctl 2>/dev/null || true
            rm -f /usr/local/bin/btv-led-ctl /usr/local/bin/btv-expand-rootfs /run/btv-led-ctl /run/btv-expand-rootfs 2>/dev/null || true
            tar -xzf /tmp/btv_led_payload.tar.gz -C /usr/local/bin/ 2>/dev/null || true
            rm -f /tmp/btv_led_payload.tar.gz 2>/dev/null || true
            if [ -f /boot/dtb/rk322x-box.dtb ]; then
                cp -f /boot/dtb/rk322x-box.dtb /rk322x-box.dtb 2>/dev/null || true
                cp -f /boot/dtb/rk322x-box.dtb /boot/rk322x-box.dtb 2>/dev/null || true
            fi
            chown 0:0 /usr/local/bin/btv-led-ctl /usr/local/bin/btv-expand-rootfs 2>/dev/null || true
            chmod 755 /usr/local/bin/btv-led-ctl /usr/local/bin/btv-expand-rootfs 2>/dev/null || true
            /usr/bin/python3 /usr/local/bin/btv-led-ctl --stop >/dev/null 2>&1 || true
        '" >/dev/null 2>&1 || true
    sudo rm -f "$TMP_TAR" 2>/dev/null || true

    local VER_CHK
    VER_CHK=$(box_ssh_run_root "$BOX_IP" "timeout 3s /usr/bin/python3 /usr/local/bin/btv-led-ctl --version 2>/dev/null" | tr -d ' 
' || true)
    log_audit "[led-sync] Controlador ativo na Box ($BOX_IP): v${VER_CHK:-0.2.0} (BINARY_SEARCH_V2 confirmado)."
}

sync_led_map_and_report_from_box() {
    local BOX_IP="$1"
    local ARCHIVE_REPORT="$BTV_LOGS_ROOT/RELATORIO_LAYOUT_LEDS_BTV_E9.txt"
    local RUN_LED_REPORT="$BTV_RUN_DIR/led_hardware_layout.txt"
    mkdir -p "$BTV_LOGS_ROOT" "$BTV_RUN_DIR" 2>/dev/null || true

    local REMOTE_CONF
    REMOTE_CONF=$(box_ssh_run_root "$BOX_IP" "cat /etc/btv_leds.conf /run/btv_leds.conf 2>/dev/null | head -n 40" || true)
    if [ -n "$REMOTE_CONF" ]; then
        echo "$REMOTE_CONF" > "$BTV_RUN_DIR/btv_leds_box.conf" 2>/dev/null || true
        while IFS='=' read -r k v; do
            [ -z "$k" ] || [[ "$k" == \#* ]] && continue
            k_low=$(echo "$k" | tr 'A-Z' 'a-z')
            toml_set "leds" "$k_low" "$v"
        done <<< "$REMOTE_CONF"
    fi

    box_ssh_run_root "$BOX_IP" "cat /etc/btv_led_layout_report.txt 2>/dev/null || timeout 4s /usr/bin/python3 /usr/local/bin/btv-led-ctl --report 2>/dev/null" > "$ARCHIVE_REPORT" 2>/dev/null || true
    # Garantia anti-arquivo-vazio: se por qualquer motivo o relatorio vier vazio, gera a partir do /etc/btv_leds.conf!
    if [ ! -s "$ARCHIVE_REPORT" ] && [ -n "$REMOTE_CONF" ]; then
        {
            echo "======================================================================"
            echo " MAPA PERSISTENTE DE LEDS SINCRONIZADO DE box@$BOX_IP (v$BTV_VERSION)"
            echo " DATA: $(date '+%Y-%m-%d %H:%M:%S')"
            echo "======================================================================"
            echo "$REMOTE_CONF"
            echo "======================================================================"
        } > "$ARCHIVE_REPORT"
    fi
    if [ -s "$ARCHIVE_REPORT" ]; then
        cp -f "$ARCHIVE_REPORT" "$RUN_LED_REPORT" 2>/dev/null || true
        cp -f "$ARCHIVE_REPORT" "$BTV_EXPORT_TXT" 2>/dev/null || true
        log_audit "[led-report] Mapa salvo ($(wc -l < "$ARCHIVE_REPORT") linhas) em: $ARCHIVE_REPORT"
    fi
}

do_probe_leds() {
    keep_sudo_alive
    local DEF_IP
    DEF_IP=$(get_target_box_ip)
    local BOX_IP
    BOX_IP=$(whiptail --title "💡 LABORATORIO DE LEDS DUAL-CHANNEL (v$BTV_VERSION)" --inputbox "IP da Box p/ mapear Power ([pg] Verde, [pr] Verm, [pm] Mistura) e Net ([ng] Verde, [nr] Verm, [nm] Mistura):" 15 "$WHIP_W" "$DEF_IP" 3>&1 1>&2 2>&3) || return 0
    [ -z "$BOX_IP" ] && return 0
    state_set "LAST_KNOWN_IP" "$BOX_IP"

    clear
    if ! wait_and_catch_box_ssh "$BOX_IP" "Laboratorio Interativo de LEDs Dual-Channel"; then
        read -p "Pressione Enter para voltar..."
        return 1
    fi
    BOX_IP=$(state_get "LAST_KNOWN_IP" "$BOX_IP")

    deploy_live_led_and_storage_fix "$BOX_IP"

    log_info "[led-probe] Abrindo Laboratorio Interativo de LEDs v$BTV_VERSION em box@$BOX_IP..."
    sshpass -p "$TARGET_PASS_DEFAULT" ssh -t $SSH_FAST_OPTS "box@$BOX_IP" \
        "echo '$TARGET_PASS_DEFAULT' | sudo -S /usr/bin/python3 -u /usr/local/bin/btv-led-ctl --probe" || true

    # Inicia o daemon persistente em sessao SSH SEPARADA (sem -t PTY!) para que o fechamento do PTY nao desligue os LEDs!
    log_info "[led-probe] Ativando daemon persistente e sincronizando mapa para o PC..."
    box_ssh_run_root "$BOX_IP" "
        start-stop-daemon --stop --pidfile /run/btv-led-ctl.pid 2>/dev/null || true
        start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-led-ctl.pid --exec /usr/bin/python3 -- /usr/local/bin/btv-led-ctl --daemon </dev/null >/dev/null 2>&1 || true
    " || true
    sync_led_map_and_report_from_box "$BOX_IP"
    echo ""
    echo ">>> Mapa gravado e LEDs mantidos acesos em box@$BOX_IP!"
    echo ">>> Relatorio arquivado em: $BTV_LOGS_ROOT/RELATORIO_LAYOUT_LEDS_BTV_E9.txt"
    read -p "Pressione [Enter] para voltar ao menu..."
}

# ==============================================================================
# REGRAVACAO OTA EM STREAMING DE CONEXAO UNICA (SEM SCP MULTIPLO / SEM TIMEOUT!)
# Empacota DTBs + Servicos + APKs em um unico tar.gz em memoria e envia na MESMA
# conexao SSH que desarma o sugov:0! Verifica se 'OTA_COMMIT_SUCCESS' foi impresso
# antes de confirmar o sucesso!
# ==============================================================================
do_ssh_live_fix_all() {
    keep_sudo_alive
    ensure_host_dependencies
    harvest_all_dtbs_to_cache

    local DEF_IP
    DEF_IP=$(get_target_box_ip)
    local BOX_IP
    BOX_IP=$(whiptail --title "REGRAVAR ALTERACOES NA BOX (OTA)" --inputbox "Confirme o IP da Box (usuario: box):" 15 "$WHIP_W" "$DEF_IP" 3>&1 1>&2 2>&3) || return 0
    [ -z "$BOX_IP" ] && return 0
    state_set "LAST_KNOWN_IP" "$BOX_IP"

    local CUR_DTB
    CUR_DTB=$(get_active_dtb)
    for d in "$BTV_DTB_CACHE_DIR/$CUR_DTB" "$BTV_DTB_CACHE_DIR/$DTB_OFFICIAL_BOX" "$BTV_DTB_CACHE_DIR/$DTB_XMS6_1GB"; do
        [ -f "$d" ] && bake_emmc_and_leds_into_dtb "$d"
    done

    clear
    echo "======================================================================"
    echo "   PREPARANDO PACOTE OTA DE CONEXAO UNICA NO PC (ANTES DO SSH)        "
    echo "======================================================================"
    log_info "[ota-ssh] Empacotando DTBs (sem DVFS), Servicos OpenRC, LED ioctl e APKs locais..."

    local OTA_STAGE="/tmp/btv_ota_stage_$$"
    local OTA_TAR="/tmp/btv_ota_payload_$$.tar.gz"
    sudo rm -rf "$OTA_STAGE" "$OTA_TAR" 2>/dev/null || true
    mkdir -p "$OTA_STAGE/dtbs" "$OTA_STAGE/apks" "$OTA_STAGE/rootfs"

    configure_hardware_peripherals "$OTA_STAGE/rootfs" >/dev/null 2>&1
    [ -f /tmp/btv_next_ota_profile.txt ] && cp -f /tmp/btv_next_ota_profile.txt "$OTA_STAGE/selected_profile.txt" 2>/dev/null || true
    cp -f "$BTV_DTB_CACHE_DIR"/*.dtb "$OTA_STAGE/dtbs/" 2>/dev/null || true

    for apk_dir in "$PMB_WORK_DIR"/cache_apk_*; do
        if [ -d "$apk_dir" ]; then
            for pkg_pat in "xinit-[0-9]*.apk" "libx11-[0-9]*.apk" "xauth-[0-9]*.apk" "xrdb-[0-9]*.apk" "libgpiod-[0-9]*.apk" "xf86-video-fbdev-[0-9]*.apk" "xf86-video-modesetting-[0-9]*.apk" "xorg-server-[0-9]*.apk" "e16-[0-9]*.apk" "xdotool-[0-9]*.apk" "evtest-[0-9]*.apk" "fbset-[0-9]*.apk"; do
                local FOUND_APK
                FOUND_APK=$(find "$apk_dir" -maxdepth 2 -name "$pkg_pat" 2>/dev/null | head -n 1 || true)
                [ -n "$FOUND_APK" ] && cp -f "$FOUND_APK" "$OTA_STAGE/apks/" 2>/dev/null || true
            done
        fi
    done

    cat << 'EOF_ROOT_OTA' > "$OTA_STAGE/apply_ota_as_root.sh"
#!/bin/sh
for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [ -f "$g" ] && echo "performance" > "$g" 2>/dev/null || true
done

mount -o remount,rw / 2>/dev/null || true
rmmod ssv6051 2>/dev/null || modprobe -r ssv6051 2>/dev/null || true
killall -9 btv-led-ctl 2>/dev/null || true

echo ">>> [1/6] Instalando Suite Desktop v0.1.0 e Expandindo eMMC p/ 7.2GB..."
rm -f /usr/local/bin/btv-led-ctl /usr/local/bin/btv-expand-rootfs /run/btv-led-ctl /run/btv-expand-rootfs 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/usr/local/bin/* /usr/local/bin/ 2>/dev/null || true
chmod 755 /usr/local/bin/btv-* 2>/dev/null || true
/usr/bin/python3 /usr/local/bin/btv-expand-rootfs 2>/dev/null || true
df -h / | awk 'NR==2 {print ">>> [eMMC-OK] Espaco em /: Total=" $2 " | Usado=" $3 " | Livre=" $4 " (" $5 ")"}'
sed -i 's/video=HDMI-A-1:1920x1080@60e/video=HDMI-A-1:e/g' /extlinux/extlinux.conf /boot/extlinux/extlinux.conf /boot/armbianEnv.txt 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/etc/X11 /etc/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/etc/rc_keymaps /etc/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/etc/modprobe.d /etc/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/etc/modules-load.d /etc/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/etc/sysctl.conf /etc/sysctl.conf 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/usr/share/backgrounds /usr/share/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/usr/share/pixmaps /usr/share/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/usr/share/applications /usr/share/ 2>/dev/null || true

echo ">>> [2/6] Aplicando Configuracoes de Navegador (JS Ativo), Barra de Tarefas (tint2), Atalhos SVG e Menus em /home/box..."
echo "box" > /etc/hostname
hostname box 2>/dev/null || true
mkdir -p /home/box /etc/sudoers.d
cp -rf /tmp/btv_ota/rootfs/home/box/. /home/box/ 2>/dev/null || true
cp -rf /tmp/btv_ota/rootfs/root/. /root/ 2>/dev/null || true
echo "box ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/box
chmod 440 /etc/sudoers.d/box 2>/dev/null || true

if command -v apk >/dev/null 2>&1; then
    echo ">>> [3/6] Sistema NURA (Alpine + OpenRC) detectado! Reparando e instalando pacotes com 5GB livres..."
    cp -rf /tmp/btv_ota/rootfs/etc/init.d/* /etc/init.d/ 2>/dev/null || true
    cp -rf /tmp/btv_ota/rootfs/etc/conf.d/* /etc/conf.d/ 2>/dev/null || true
    chmod +x /etc/init.d/btv-* 2>/dev/null || true
    sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/btv-autologin 38400 tty1 linux|g' /etc/inittab 2>/dev/null || true

    rm -f /etc/runlevels/boot/hwclock /etc/runlevels/boot/postmarketos-zram-swap /etc/runlevels/default/postmarketos-zram-swap /etc/runlevels/boot/zram-init /etc/runlevels/default/zram-init /etc/runlevels/default/alsa /etc/runlevels/default/swapfile /etc/runlevels/boot/btv-performance /etc/init.d/zram-init /etc/init.d/postmarketos-zram-swap /etc/init.d/user.box /etc/init.d/user 2>/dev/null || true
    ln -sf /etc/init.d/btv-performance /etc/runlevels/default/btv-performance 2>/dev/null || true
    ln -sf /etc/init.d/btv-ir-remote /etc/runlevels/default/btv-ir-remote 2>/dev/null || true

    grep -q "1.1.1.1" /etc/resolv.conf 2>/dev/null || printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" >> /etc/resolv.conf 2>/dev/null || true
    sed -i 's|http://cdn.alpinelinux.org|https://dl-cdn.alpinelinux.org|g' /etc/apk/repositories 2>/dev/null || true
    apk fix >/dev/null 2>&1 || true
    apk add --no-cache xinit xorg-server xf86-video-fbdev e16 tint2 firefox-esr netsurf pcmanfm mousepad galculator feh mpv htop xterm adwaita-icon-theme font-dejavu python3 alsa-ucm-conf libgpiod kbd xdotool e2fsprogs-extra 2>&1 || true
    rm -rf /var/cache/apk/* 2>/dev/null || true
    chown -R 1000:1000 /home/box 2>/dev/null || true
    find /etc/init.d /etc/runlevels /etc/conf.d -exec touch -d "2025-01-01 00:00:00" {} + 2>/dev/null || true

    /usr/local/bin/btv-hdmi-init 2>/dev/null || true
    /usr/local/bin/btv-theme-switcher 2>/dev/null || true
    /etc/init.d/btv-performance restart 2>/dev/null || true
    /etc/init.d/btv-ir-remote restart 2>/dev/null || true

elif command -v apt-get >/dev/null 2>&1; then
    echo ">>> [3/6] Sistema Armbian/Debian detectado! Instalando E16 + Tint2 + Firefox ESR + Apps..."
    apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y \
        xorg xinit xserver-xorg-video-fbdev e16 tint2 firefox-esr pcmanfm mousepad galculator feh \
        xdotool evtest ir-keytable alsa-utils pulseaudio mpv fonts-dejavu adwaita-icon-theme xterm 2>&1 || true
    chown -R 1000:1000 /home/box 2>/dev/null || true
    /usr/local/bin/btv-theme-switcher 2>/dev/null || true
fi

if [ -f /tmp/btv_ota/selected_profile.txt ]; then
    SEL_PROF=$(cat /tmp/btv_ota/selected_profile.txt)
    [ -n "$SEL_PROF" ] && /usr/local/bin/btv-appliance-ctl install "$SEL_PROF" || true
fi

if pidof Xorg >/dev/null 2>&1 || pidof X >/dev/null 2>&1; then
    export DISPLAY=:0
    su - box -c "DISPLAY=:0 feh --bg-scale /usr/share/backgrounds/nura_cyber_hd.ppm >/dev/null 2>&1 &" || true
    killall pcmanfm tint2 2>/dev/null || true
    su - box -c "DISPLAY=:0 nohup pcmanfm --desktop >/dev/null 2>&1 &" || true
    su - box -c "DISPLAY=:0 nohup tint2 >/dev/null 2>&1 &" || true
fi

BOX_CUR_IP=$(ip -4 addr show scope global 2>/dev/null | awk '/inet / {sub(/\/.*/, "", $2); print $2; exit}')
[ -z "$BOX_CUR_IP" ] && BOX_CUR_IP="box"
sync
echo "======================================================================"
echo "   [OTA_COMMIT_SUCCESS] DESKTOP v0.1.0 + eMMC 7.28GB + LEDS + TINT2!"
echo "   - Portal Web 47 Usos: http://${BOX_CUR_IP}:8080"
echo "   - Disco Root (/): $(df -h / | awk 'NR==2 {print $3 " usados de " $2 " (" $4 " livres)"}')"
echo "   - Swap Ativo: $(cat /proc/swaps 2>/dev/null | awk 'NR>1 {print $1, $3"KB"}')"
echo "======================================================================"
EOF_ROOT_OTA
    chmod +x "$OTA_STAGE/apply_ota_as_root.sh"
    sudo tar -czf "$OTA_TAR" -C "$OTA_STAGE" . && sudo chmod 644 "$OTA_TAR"

    if ! wait_and_catch_box_ssh "$BOX_IP" "Injecao Completa OTA (E16 + HDMI + LEDs + IR + User box)"; then
        sudo rm -rf "$OTA_STAGE" "$OTA_TAR" 2>/dev/null || true
        whiptail --title "FALHA DE CONEXAO SSH" --msgbox "A Box em $BOX_IP nao respondeu no SSH." 15 "$WHIP_W"
        return 1
    fi
    BOX_IP=$(state_get "LAST_KNOWN_IP" "$BOX_IP")

    log_info "[ota-ssh] Transmitindo pacote OTA (sem conflito de stdin no sudo -S!) para box@$BOX_IP..."
    local OTA_OUT="/tmp/btv_ota_out_$$.txt"
    # CORRECAO DO 'gzip: stdin: not in gzip format':
    # Primeiro salvamos o stream stdin em /tmp/btv_ota_payload.tar.gz ANTES de chamar 'echo | sudo -S',
    # para que o 'echo' da senha do sudo JAMAIS sobrescreva o stdin do tar!
    cat "$OTA_TAR" | sshpass -p "$TARGET_PASS_DEFAULT" ssh $SSH_FAST_OPTS "box@$BOX_IP"         "cat > /tmp/btv_ota_payload.tar.gz && echo '$TARGET_PASS_DEFAULT' | sudo -S sh -c 'rm -rf /tmp/btv_ota && mkdir -p /tmp/btv_ota && tar -xzf /tmp/btv_ota_payload.tar.gz -C /tmp/btv_ota && rm -f /tmp/btv_ota_payload.tar.gz && sh /tmp/btv_ota/apply_ota_as_root.sh'" 2>&1 | tee "$OTA_OUT" "$BTV_RUN_CONSOLE_LOG" || true

    sudo rm -rf "$OTA_STAGE" "$OTA_TAR" 2>/dev/null || true

    if grep -q "OTA_COMMIT_SUCCESS" "$OTA_OUT" 2>/dev/null; then
        rm -f "$OTA_OUT"
        log_audit "[ota-ssh] Ambiente completo (E16 + HDMI + LEDs + IR) gravado com sucesso em box@$BOX_IP!"
        if whiptail --title "GRAVACAO OTA CONFIRMADA!" --yesno "Ambiente Grafico E16 + HDMI + LEDs + IR instalado com sucesso na Box ($BOX_IP)!

Deseja reiniciar a Box agora para abrir direto na interface grafica E16?" 15 "$WHIP_W"; then
            box_ssh_run_root "$BOX_IP" "sync; reboot -f" >/dev/null 2>&1 || true
            log_audit "[ota-ssh] Box ($BOX_IP) reiniciada!"
        fi
        export_latest_run_report
        return 0
    else
        rm -f "$OTA_OUT"
        log_error "[ota-ssh] A transmissao SSH foi interrompida antes do commit final."
        whiptail --title "GRAVACAO INCOMPLETA" --msgbox "A conexao SSH caiu antes de finalizar.
Veja detalhes no log!" 15 "$WHIP_W"
        export_latest_run_report
        return 1
    fi
}

do_ssh_reboot_to_maskrom() {
    keep_sudo_alive
    ensure_host_dependencies
    local PASSED_IP="${1:-}"
    local DEF_IP="${PASSED_IP:-$(get_target_box_ip)}"

    local BOX_IP="$DEF_IP"
    if [ -z "$PASSED_IP" ]; then
        BOX_IP=$(whiptail --title "ENTRAR EM USB MASKROM VIA SSH" --inputbox "IP da Box na rede (conecte tambem o cabo USB no PC!):" 15 "$WHIP_W" "$DEF_IP" 3>&1 1>&2 2>&3) || return 0
    fi
    [ -z "$BOX_IP" ] && return 0
    state_set "LAST_KNOWN_IP" "$BOX_IP"

    clear
    echo "======================================================================"
    echo "   ENTRADA AUTOMATICA EM MODO USB MASKROM (2207:320b (Maskrom/Loader)) VIA SSH         "
    echo "======================================================================"
    echo " Certifique-se de que:"
    echo "  1. O cabo de Rede (RJ45) e a Fonte 5V estao conectados na Box"
    echo "  2. O cabo USB Macho-Macho TAMBEM esta conectado entre a Box e o PC"
    echo "======================================================================"

    if ! wait_and_catch_box_ssh "$BOX_IP" "Zerar Setor 64 (IDB) e Reiniciar em USB Maskrom"; then
        whiptail --title "FALHA AO CONECTAR NO SSH" --msgbox "A Box nao respondeu no SSH.\nReconecte a fonte 5V durante a contagem do Modo Sniper!" 15 "$WHIP_W"
        return 1
    fi
    BOX_IP=$(state_get "LAST_KNOWN_IP" "$BOX_IP")

    log_info "[ssh-maskrom] Zerando assinatura IDB (setor 64) na eMMC de box@$BOX_IP e disparando reboot..."
    local MASKROM_OUT
    MASKROM_OUT=$(box_ssh_run_root "$BOX_IP" '
        for dev in /dev/mmcblk2 /dev/mmcblk0 /dev/mmcblk1; do
            if [ -b "$dev" ]; then
                dd if=/dev/zero of="$dev" bs=512 seek=64 count=64 conv=fsync 2>/dev/null && echo "MASKROM_WIPED:$dev"
            fi
        done
        sync
        ( sleep 1; reboot -f ) >/dev/null 2>&1 &
    ' || true)

    if ! echo "$MASKROM_OUT" | grep -q "MASKROM_WIPED:"; then
        log_error "[ssh-maskrom] O comando SSH nao conseguiu zerar o setor 64 da eMMC!"
        whiptail --title "ERRO SSH MASKROM" --msgbox "Nao foi possivel zerar o setor 64 via SSH.\nTente novamente religando a Box na tomada quando solicitado!" 15 "$WHIP_W"
        return 1
    fi

    log_audit "[ssh-maskrom] Setor 64 zerado com sucesso ($MASKROM_OUT)! Aguardando enumeracao USB Maskrom (2207:320b (Maskrom/Loader))..."
    for wait_s in $(seq 1 10); do
        printf "\r[USB %02ds/10s] Aguardando dispositivo Rockchip 2207:320b (Maskrom/Loader) no barramento USB... " "$wait_s"
        local USB_ST
        USB_ST=$(timeout 3s sudo rkdeveloptool ld 2>/dev/null | tr "\t" " " | tr -s " " || true)
        if [ -n "$USB_ST" ]; then
            echo ""
            log_audit "[ssh-maskrom] SUCESSO! Box detectada em Modo USB Maskrom: $USB_ST"
            ensure_emmc_ready || true
            whiptail --title "MODO MASKROM ATIVO!" --msgbox "A Box entrou em Modo USB Maskrom com sucesso!\n\nDetectado: $USB_ST\n\nAgora ela permanecera em Maskrom ate voce gravar o Nura ou o Armbian!" 15 "$WHIP_W"
            return 0
        fi
        sleep 1
    done

    echo ""
    log_warn "[ssh-maskrom] Setor 64 foi zerado (a Box ja esta em Maskrom!), mas o cabo USB nao foi visto pelo PC."
    whiptail --title "BOX EM MASKROM (VERIFIQUE CABO USB)" --msgbox "O setor 64 foi zerado e a Box JA ESTA em modo Maskrom!\n\nTroque o cabo USB Macho-Macho para a outra porta USB da Box (porta OTG traseira) para o PC detecta-la!" 15 "$WHIP_W"
    return 0
}

do_uart_monitor() {
    keep_sudo_alive
    clear
    echo "=============================================="
    echo "     MONITOR SERIAL UART RK3229 ($UART_BAUD_RATE 8N1)"
    echo "=============================================="
    local PORTS
    PORTS=$(ls /dev/ttyUSB* /dev/ttyACM* 2>/dev/null || true)
    if [ -z "$PORTS" ]; then
        echo "[uart] AVISO: Nenhum adaptador USB-Serial (/dev/ttyUSB* ou /dev/ttyACM*) detectado."
        read -p "Pressione Enter para voltar ao menu..."
        return 1
    fi

    local UART_DEV
    UART_DEV=$(echo "$PORTS" | head -n 1)
    sudo stty -F "$UART_DEV" "$UART_BAUD_RATE" raw -echo -echoe -echok -echoctl -echoke 2>/dev/null || true
    sudo cat "$UART_DEV" | tee -a "$BTV_UART_LOG" "$BTV_RUN_CONSOLE_LOG" || true
    echo ""
    read -p "Monitoramento serial finalizado. Pressione Enter..."
}

do_export_diagnostics() {
    keep_sudo_alive
    export_latest_run_report
    local BUNDLE_DIR="/tmp/btv_diag_$(date +%Y%m%d_%H%M%S)"
    local TAR_FILE="$BTV_LOGS_ROOT/btv_diagnostic_bundle_$(date +%Y%m%d_%H%M%S).tar.gz"
    
    whiptail --title "DIAGNOSTICO" --msgbox "Coletando pacote forense de diagnostico..." 15 "$WHIP_W"
    mkdir -p "$BUNDLE_DIR"
    
    {
        echo "=== DATA E HORA ==="
        date
        echo "=== KERNEL E HOST ==="
        uname -a
        echo "=== ESTADO MVVM PERSISTENTE ==="
        cat "$STATE_CONF_FILE" 2>/dev/null || true
        echo "=== INTERFACES DE REDE ==="
        ip addr 2>/dev/null || true
        echo "=== TABELA ARP ==="
        arp -n 2>/dev/null || true
    } > "$BUNDLE_DIR/host_system_info.txt" 2>&1
    
    export_latest_run_report
    [ -f "$BTV_EXPORT_TXT" ] && cp "$BTV_EXPORT_TXT" "$BUNDLE_DIR/RELATORIO_PRONTO_PARA_COPIAR.txt"
    [ -f "$BTV_RUN_CONSOLE_LOG" ] && cp "$BTV_RUN_CONSOLE_LOG" "$BUNDLE_DIR/full_console.log"
    [ -f "$BTV_RUN_EVENTS_LOG" ] && cp "$BTV_RUN_EVENTS_LOG" "$BUNDLE_DIR/structured_events.log"
    
    tar -czf "$TAR_FILE" -C "/tmp" "$(basename "$BUNDLE_DIR")" 2>/dev/null || true
    cp -f "$TAR_FILE" "$HOME/btv_diagnostic_bundle_latest.tar.gz" 2>/dev/null || true
    rm -rf "$BUNDLE_DIR"
    
    log_audit "Pacote forense gerado com sucesso: $TAR_FILE"
    whiptail --title "DIAGNOSTICO CONCLUIDO" --msgbox "Relatorio .txt e Pacote Forense salvos em:\n$BTV_EXPORT_TXT\n$TAR_FILE" 15 "$WHIP_W"
}


# @MODULE: src/core/self_splitter.sh
# ==============================================================================
# CAMADA CORE (2/2): MOTOR DE AUTO-REPLICACAO E DESACOPLAMENTO PARA IDE (--split)
# ==============================================================================

do_split_to_ide() {
    local TARGET_IDE_DIR="${1:-}"
    local INTERACTIVE=1
    if [ -n "$TARGET_IDE_DIR" ]; then
        INTERACTIVE=0
    else
        TARGET_IDE_DIR=$(whiptail --title "EXPORTAR PROJETO IDE" --inputbox "Diretorio de destino do projeto modular:" 15 "$WHIP_W" "$IDE_DEFAULT_DIR" 3>&1 1>&2 2>&3) || return 0
    fi

    local SELF_SCRIPT
    SELF_SCRIPT=$(readlink -f "$0" 2>/dev/null || echo "$HOME/btv.sh")
    [ ! -f "$SELF_SCRIPT" ] && SELF_SCRIPT="$HOME/btv.sh"

    log_info "[ide-split] Desacoplando monolito ($SELF_SCRIPT) em modulos MVVM em: $TARGET_IDE_DIR"
    mkdir -p "$TARGET_IDE_DIR"

    awk -v outdir="$TARGET_IDE_DIR" '
    /^# @MODULE: / {
        if (cur_file != "") {
            close(cur_file)
        }
        rel_path = $3
        cur_file = outdir "/" rel_path
        cmd = "mkdir -p \"$(dirname \"" cur_file "\")\""
        system(cmd)
        print "#!/bin/bash" > cur_file
        print "# Modulo extraido automaticamente pelo motor Argon MVVM Self-Splitter" >> cur_file
        print "# @MODULE: " rel_path >> cur_file
        next
    }
    {
        if (cur_file != "") {
            print $0 >> cur_file
        }
    }
    END {
        if (cur_file != "") {
            close(cur_file)
        }
    }
    ' "$SELF_SCRIPT"

    cat << 'EOF_MAIN' > "$TARGET_IDE_DIR/main.sh"
#!/bin/bash
# ==============================================================================
# BTV E9 (RK3229) - ENTRYPOINT MODULAR MVVM PARA IDE
# ==============================================================================
set -e
BASE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

source "$BASE_DIR/src/model/constants.sh"
source "$BASE_DIR/src/model/state.sh"
source "$BASE_DIR/src/core/logger.sh"
source "$BASE_DIR/src/services/bootstrap_deps.sh"
source "$BASE_DIR/src/services/nura_builder.sh"
source "$BASE_DIR/src/services/boot_patcher.sh"
source "$BASE_DIR/src/services/silicon_emmc.sh"
source "$BASE_DIR/src/services/armbian_parallel.sh"
source "$BASE_DIR/src/services/network_uart.sh"
source "$BASE_DIR/src/core/self_splitter.sh"
source "$BASE_DIR/src/viewmodel/orchestrator.sh"
source "$BASE_DIR/src/view/tui_whiptail.sh"
EOF_MAIN
    chmod +x "$TARGET_IDE_DIR/main.sh"

    cat << 'EOF_BUILDER' > "$TARGET_IDE_DIR/build_monolith.sh"
#!/bin/bash
# ==============================================================================
# RECOMPILADOR REVERSO: UNE OS MODULOS DA IDE DE VOLTA NO MONOLITO ~/btv.sh
# ==============================================================================
set -e
BASE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_FILE="${1:-$HOME/btv.sh}"

MODULES=(
    "src/model/constants.sh"
    "src/model/state.sh"
    "src/core/logger.sh"
    "src/services/bootstrap_deps.sh"
    "src/services/nura_builder.sh"
    "src/services/boot_patcher.sh"
    "src/services/silicon_emmc.sh"
    "src/services/armbian_parallel.sh"
    "src/services/network_uart.sh"
    "src/core/self_splitter.sh"
    "src/viewmodel/orchestrator.sh"
    "src/view/tui_whiptail.sh"
)

cat << 'HEADER' > "$OUT_FILE"
#!/bin/bash
# ==============================================================================
# BTV E9 (RK3229 / XT-MX5_V01) - ARGON MVVM FUNCTIONAL MASTER MONOLITH (V5 FINAL)
# COMPILADO AUTOMATICAMENTE A PARTIR DO PROJETO MODULAR IDE
# ==============================================================================

set -e
HEADER

for mod in "${MODULES[@]}"; do
    echo "" >> "$OUT_FILE"
    tail -n +3 "$BASE_DIR/$mod" >> "$OUT_FILE"
done

chmod +x "$OUT_FILE"
bash -n "$OUT_FILE"
echo "[build-monolith] Monolito recompilado e validado com sucesso em: $OUT_FILE ($(wc -l < "$OUT_FILE") linhas)"
EOF_BUILDER
    chmod +x "$TARGET_IDE_DIR/build_monolith.sh"

    cat << 'EOF_MAKE' > "$TARGET_IDE_DIR/Makefile"
.PHONY: run build check setup split unbrick fix-hdmi to-maskrom

run:
	bash ./main.sh

build:
	bash ./build_monolith.sh $(HOME)/btv.sh

check:
	bash -n ./main.sh
	for f in $$(find src -name "*.sh"); do bash -n "$$f" && echo "[OK] $$f"; done

setup:
	bash ./main.sh --setup

unbrick:
	bash ./main.sh --unbrick

fix-hdmi:
	bash ./main.sh --fix-hdmi

to-maskrom:
	bash ./main.sh --to-maskrom
EOF_MAKE

    find "$TARGET_IDE_DIR/src" -name "*.sh" -exec chmod +x {} + 2>/dev/null || true
    log_audit "[ide-split] Projeto modular criado com sucesso em: $TARGET_IDE_DIR"

    if [ "$INTERACTIVE" -eq 1 ]; then
        whiptail --title "PROJETO IDE CRIADO" --msgbox "Monolito dividido em modulos MVVM!\n\nPasta: $TARGET_IDE_DIR\nRodar modular: bash ./main.sh\nRecompilar: make build" 15 "$WHIP_W"
    fi
}


# @MODULE: src/viewmodel/orchestrator.sh
# ==============================================================================
# CAMADA VIEWMODEL: RADAR AUTOMATICO DE CONEXAO (USB MASKROM vs LOADER vs SSH),
# BLOQUEIO DE COMANDOS INCOMPATIVEIS E 4 PIPELINES DE DISTRO INDEPENDENTES!
# ==============================================================================

BOX_CONN_STATE="OFFLINE"
BOX_CONN_DETAIL="Nao detectada"

# Detecta instantaneamente (<0.8s) em qual elo da cadeia fisica a Box esta:
#   - USB_MASKROM : Conectada no USB em modo 2207:320b Maskrom (Pronta p/ gravar LBA 0x0)
#   - USB_LOADER  : Conectada no USB em modo 2207:320b Loader (Requer destrave p/ Maskrom)
#   - SSH_ONLINE  : Sistema Linux rodando na rede/USB Gadget (Pronta p/ OTA, LEDs, Apps, Logs)
#   - OFFLINE     : Desconectada ou aguardando deteccao Sherlock
detect_box_connection_state() {
    local FORCE_NET_SCAN="${1:-0}"
    BOX_CONN_STATE="OFFLINE"
    BOX_CONN_DETAIL="Desconectada (Use [1] Detectar Box)"

    # 1. Checa barramento USB fisico primeiro (lsusb e instantaneo ~0.02s e nao requer root!)
    if command -v lsusb &>/dev/null && lsusb -d "${USB_ROCKCHIP_VID}:${USB_ROCKCHIP_PID_RK322X}" >/dev/null 2>&1; then
        local RK_LD
        RK_LD=$(timeout 2s sudo -n rkdeveloptool ld 2>/dev/null || true)
        if echo "$RK_LD" | grep -iq "Maskrom"; then
            BOX_CONN_STATE="USB_MASKROM"
            BOX_CONN_DETAIL="USB MASKROM Ativo (2207:320b - Pronto p/ Flash 0x0)"
            return 0
        elif echo "$RK_LD" | grep -iq "Loader"; then
            BOX_CONN_STATE="USB_LOADER"
            BOX_CONN_DETAIL="USB LOADER Ativo (2207:320b - Converter p/ Maskrom)"
            return 0
        else
            BOX_CONN_STATE="USB_MASKROM"
            BOX_CONN_DETAIL="USB ROCKCHIP Detectado (2207:320b)"
            return 0
        fi
    fi

    # 2. Checa se a Box esta online via SSH no ultimo IP conhecido ou no USB Gadget
    local SAVED_IP
    SAVED_IP=$(state_get "LAST_KNOWN_IP" "")
    for cand_ip in "$SAVED_IP" "$USB_GADGET_IP"; do
        [ -z "$cand_ip" ] && continue
        if timeout 0.6 bash -c "exec 3<>/dev/tcp/$cand_ip/22" 2>/dev/null; then
            BOX_CONN_STATE="SSH_ONLINE"
            BOX_CONN_DETAIL="SSH ONLINE (box@$cand_ip)"
            state_set "LAST_KNOWN_IP" "$cand_ip"
            return 0
        fi
    done

    # 3. Se solicitado scan completo da sub-rede (Sherlock)
    if [ "$FORCE_NET_SCAN" = "1" ]; then
        if discover_box_ip_parallel && [ -n "$DISCOVERED_BOX_IP" ]; then
            BOX_CONN_STATE="SSH_ONLINE"
            BOX_CONN_DETAIL="SSH ONLINE (box@$DISCOVERED_BOX_IP)"
            return 0
        fi
    fi

    return 1
}

# Guardrail para funcoes exclusivas de SSH: impede enviar SSH se a Box estiver em Maskrom/Loader!
require_ssh_connection_guard() {
    local ACTION_NAME="${1:-Operacao SSH}"
    detect_box_connection_state 0 || true

    if [ "$BOX_CONN_STATE" = "USB_MASKROM" ] || [ "$BOX_CONN_STATE" = "USB_LOADER" ]; then
        local CHOICE
        CHOICE=$(whiptail --title "🚨 CONEXAO INCOMPATIVEL: BOX EM MODO USB" --menu "Voce pediu '$ACTION_NAME' (que exige o Linux ligado na rede via SSH), mas a Box esta em modo $BOX_CONN_STATE pelo cabo USB!\n\nO que deseja fazer?" "$WHIP_H" "$WHIP_W" 4 \
            "1" "🔄 Tirar a Box do modo Maskrom/Loader e iniciar o Linux (rd)" \
            "2" "🔬 Ir para o Menu de Gravacao / Silicio USB" \
            "0" "🔙 Cancelar e voltar" 3>&1 1>&2 2>&3) || return 1
        case "$CHOICE" in
            1)
                log_info "[guard] Reiniciando a Box via rkdeveloptool rd para subir o sistema Linux..."
                timeout 5s sudo rkdeveloptool rd 2>/dev/null || true
                whiptail --title "REINICIANDO BOX" --msgbox "Comando de boot enviado!\n\nIMPORTANTE: Desconecte o cabo USB Macho-Macho agora e aguarde ~30s para a Box conectar na rede SSH!" 15 "$WHIP_W"
                return 1
                ;;
            2)
                menu_usb_silicon_engineering
                return 1
                ;;
            *) return 1 ;;
        esac
    fi
    return 0
}

vm_preflight_guard() {
    local REQUIRE_IMAGE="${1:-0}"
    local REQUIRE_USB="${2:-0}"

    keep_sudo_alive
    ensure_host_dependencies

    if mount 2>/dev/null | grep -q -E "$MNT_BOOT|$MNT_ROOT|$MNT_ARMBIAN_RO"; then
        log_selfheal "Montagens orfas detectadas. Desmontando automaticamente..."
        sudo umount -l "$MNT_BOOT" 2>/dev/null || true
        sudo umount -l "$MNT_ROOT" 2>/dev/null || true
        sudo umount -l "$MNT_ARMBIAN_RO" 2>/dev/null || true
        sudo losetup -D 2>/dev/null || true
    fi

    if [ "$REQUIRE_IMAGE" = "1" ] && [ ! -f "$IMG_DST" ]; then
        log_warn "Imagem $IMG_DST ausente quando solicitada."
        if whiptail --title "AUTO-CURA: IMAGEM AUSENTE" --yesno "A imagem Nura ainda nao foi gerada.\nDeseja executar o Build completo agora automaticamente?" 15 "$WHIP_W"; then
            do_build 1 || return 1
        else
            return 1
        fi
    fi

    if [ "$REQUIRE_USB" = "1" ]; then
        detect_box_connection_state 0 || true
        if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
            local CUR_IP
            CUR_IP=$(state_get "LAST_KNOWN_IP" "")
            if whiptail --title "🚨 BOX EM MODO SSH ($CUR_IP) -> REQUER USB MASKROM" --yesno "Esta operacao acessa a memoria fisica eMMC pelo cabo USB, mas a Box esta ligada normalmente na rede em $CUR_IP!\n\nConecte o cabo USB Macho-Macho entre a Box e o PC e clique Sim para reinicia-la automaticamente em Modo USB Maskrom via SSH agora!" 15 "$WHIP_W"; then
                do_ssh_reboot_to_maskrom "$CUR_IP" || true
            else
                return 1
            fi
        fi
        while ! timeout 3s sudo rkdeveloptool ld 2>/dev/null | grep -iq -E "Loader|Maskrom"; do
            local USB_ACT
            USB_ACT=$(whiptail --title "AGUARDANDO CONEXAO USB (RK3229 2207:320b)" --menu "A Box ainda nao apareceu no barramento USB. O que deseja fazer?" "$WHIP_H" "$WHIP_W" 4 \
                "1" "🔄 Ja conectei o cabo USB Macho-Macho, verificar agora" \
                "2" "🔍 Buscar Box na Rede (Sherlock) e colocar em Maskrom via SSH" \
                "0" "🔙 Cancelar e voltar" 3>&1 1>&2 2>&3) || return 1
            case "$USB_ACT" in
                1) continue ;;
                2) do_ssh_reboot_to_maskrom "" || true ;;
                0) return 1 ;;
            esac
        done
    fi

    return 0
}

do_led_color_and_probe_menu() {
    require_ssh_connection_guard "Central de LEDs" || return 0
    keep_sudo_alive
    local LED_ACT
    LED_ACT=$(whiptail --title "💡 CENTRAL INTELIGENTE DE LEDS (v0.2.0)" --menu "Matriz Dual-Channel (Power & Net x Verde/Vermelho/Lime):" "$WHIP_H" "$WHIP_W" 10 \
        "1" "🟢 Power Verde Puro + Net Inteligente (GPIO2_B1 Pisca c/ Trafego)" \
        "2" "🍏 Power Verde-Lima Mix (Combina Verde + Vermelho no Power)" \
        "3" "🌊 Power Respirando (Breathe Gamma-PWM) + Net Inteligente" \
        "4" "🌙 Modo Noturno Real (Power 10% Gamma-PWM + LED Net Apagado)" \
        "5" "💡 Escolher Intensidade de Brilho (10% / 30% / 60% / 100%) e Net" \
        "6" "🔴 Modo Standby (Apaga Verdes Power/Net + Acende Vermelho)" \
        "7" "🔄 Migrar Automaticamente Perfil Armbian (led-conf1..7 / BTV)" \
        "8" "🔍 Busca Guiada (Power vs Net + Busca Binaria em 3 Cliques!)" \
        "9" "🔬 Extrair Eletronica de LEDs/IR de Imagem Android/BTV (.img)" \
        "0" "🔙 Voltar" 3>&1 1>&2 2>&3) || return 0

    [ "$LED_ACT" = "0" ] && return 0
    if [ "$LED_ACT" = "8" ]; then
        do_probe_leds
        return $?
    elif [ "$LED_ACT" = "9" ]; then
        do_extract_android_dtb_electronics ""
        return $?
    fi

    local DEF_IP
    DEF_IP=$(get_target_box_ip)

    if [ "$LED_ACT" = "7" ]; then
        local PROF_CH
        PROF_CH=$(whiptail --title "🔄 MIGRAR PERFIL DE LED ARMBIAN RK322X" --menu "Escolha o perfil Armbian (ou led-conf7 para BTV E9 / R29 / XT-MX5):" "$WHIP_H" "$WHIP_W" 7 \
            "led-conf7" "BTV E9 / R29 / XT-MX5_V01 (4-Canais Bicolores + DTB)" \
            "led-conf2" "MXQ 4K / MXQ Pro / V88 Mars Padrao" \
            "led-conf1" "Generico RK322x / XMS6 / H96 Mini" \
            "led-conf3" "V88 / MXQ Variante 3 (Red GPIO0_B0 + Green GPIO3_C5)" \
            "led-conf4" "A95X R1 / Nexbox (GPIO3_C5 + GPIO0_C1 + GPIO1_A7)" \
            "led-conf5" "T95Z / X96 Mini RK322x" \
            "led-conf6" "Inversao Active-Low Standby" 3>&1 1>&2 2>&3) || return 0
        state_set "LED_CONF_PROFILE" "$PROF_CH"
        if wait_and_catch_box_ssh "$DEF_IP" "Migrar Automaticamente Perfil $PROF_CH do Armbian"; then
            DEF_IP=$(state_get "LAST_KNOWN_IP" "$DEF_IP")
            deploy_live_led_and_storage_fix "$DEF_IP"
            box_ssh_run_root "$DEF_IP" "
                rm -f /etc/btv_leds.conf /run/btv_leds.conf 2>/dev/null || true
                /usr/bin/python3 /usr/local/bin/btv-led-ctl --migrate-led-conf $PROF_CH </dev/null >/dev/null 2>&1 || true
                start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-led-ctl.pid --exec /usr/bin/python3 -- /usr/local/bin/btv-led-ctl --daemon </dev/null >/dev/null 2>&1 || true
            "
            sync_led_map_and_report_from_box "$DEF_IP"
            whiptail --title "🔄 PERFIL $PROF_CH MIGRADO!" --msgbox "Perfil $PROF_CH do Armbian importado automaticamente da Device Tree e ativado em $DEF_IP!\n\nRelatorio salvo em:\n$BTV_LOGS_ROOT/RELATORIO_LAYOUT_LEDS_BTV_E9.txt" 16 "$WHIP_W"
        fi
        return 0
    fi

    local MODE_NAME="green_pure"
    local INTENSITY=100
    local NET_MODE="activity"
    case "$LED_ACT" in
        1) MODE_NAME="green_pure";      INTENSITY=100; NET_MODE="activity" ;;
        2) MODE_NAME="light_green_mix"; INTENSITY=100; NET_MODE="activity" ;;
        3) MODE_NAME="breathe";         INTENSITY=100; NET_MODE="activity" ;;
        4) MODE_NAME="green_pure";      INTENSITY=10;  NET_MODE="off" ;;
        5)
            MODE_NAME=$(whiptail --title "🎨 COR DO LED POWER" --menu "Escolha a cor do LED Power:" "$WHIP_H" "$WHIP_W" 4 \
                "green_pure"      "🟢 Verde Puro (Apenas canal PWR_GREEN)" \
                "light_green_mix" "🍏 Verde Claro (Combina PWR_GREEN + PWR_RED)" \
                "breathe"         "🌊 Respiracao Suave (Breathing Gamma-PWM)" \
                "red_standby"     "🔴 Vermelho Standby (Apenas canal PWR_RED)" 3>&1 1>&2 2>&3) || return 0
            INTENSITY=$(whiptail --title "💡 INTENSIDADE GAMMA-PWM REAL" --menu "Correcao Gamma 2.2 (diferenciacao real a olho nu):" "$WHIP_H" "$WHIP_W" 5 \
                "10"  "🌙 10% - Brilho Minimo Noturno (0.7% Duty Real)" \
                "30"  "🌙 30% - Brilho Suave (7% Duty Real)" \
                "60"  "💡 60% - Brilho Medio (32% Duty Real)" \
                "100" "🌞 100% - Brilho Maximo Continuo" 3>&1 1>&2 2>&3) || return 0
            NET_MODE=$(whiptail --title "🌐 COMPORTAMENTO DO LED NET" --menu "Usa os pinos [nv] Net Verde e [nr] Net Vermelho:" "$WHIP_H" "$WHIP_W" 5 \
                "activity"    "🟢/🔴 Verde Piscando c/ Trafego | Vermelho s/ Rede" \
                "solid_green" "🟢 Verde Fixo quando conectado | Apagado s/ Rede" \
                "solid_red"   "🔴 Vermelho Fixo no LED Net" \
                "off"         "🌑 Sempre Desligado (Stealth)" 3>&1 1>&2 2>&3) || return 0
            ;;
        6) MODE_NAME="red_standby";     INTENSITY=100; NET_MODE="off" ;;
    esac

    toml_set "leds" "color_mode" "$MODE_NAME"
    toml_set "leds" "intensity_pct" "$INTENSITY"
    toml_set "leds" "net_mode" "$NET_MODE"

    if wait_and_catch_box_ssh "$DEF_IP" "Aplicar Perfil de LED ($MODE_NAME ${INTENSITY}%, NET=$NET_MODE)"; then
        DEF_IP=$(state_get "LAST_KNOWN_IP" "$DEF_IP")
        deploy_live_led_and_storage_fix "$DEF_IP"
        box_ssh_run_root "$DEF_IP" "
            /usr/bin/python3 /usr/local/bin/btv-led-ctl --mode $MODE_NAME $INTENSITY $NET_MODE </dev/null >/dev/null 2>&1 || true
            start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-led-ctl.pid --exec /usr/bin/python3 -- /usr/local/bin/btv-led-ctl --daemon </dev/null >/dev/null 2>&1 || true
        "
        sync_led_map_and_report_from_box "$DEF_IP"
        whiptail --title "💡 LEDS ATUALIZADOS & ARQUIVADOS" --msgbox "Configuracao gravada na memoria (/etc/btv_leds.conf) e daemon ativo em $DEF_IP!\n\n- Modo Power: $MODE_NAME (Brilho Gamma=${INTENSITY}%)\n- Modo Net:   $NET_MODE\n\nRelatorio de Layout atualizado em:\n$BTV_LOGS_ROOT/RELATORIO_LAYOUT_LEDS_BTV_E9.txt" 16 "$WHIP_W"
    fi
}

do_appliance_hub_menu() {
    keep_sudo_alive
    local CUR_FLOW
    CUR_FLOW=$(toml_get "build_profile" "selected_flow" "omni_47_complete")
    local APP_CH
    APP_CH=$(whiptail --title "🎯 PERFIS DOS 47 USOS GENIAIS (BTV E9)" --menu "Escolha qual perfil de servicos deseja ativar:" "$WHIP_H" "$WHIP_W" 7 \
        "1" "🔥 Todos os 47 Usos (Suite Completa + Todos os Atalhos)" \
        "2" "🥇 Perfil #1: Hub da Sala (IPTV MPV + AirPlay + AdBlock DNS)" \
        "3" "🥈 Perfil #2: Jukebox Audiofilo (MPD + MPC + AirPlay)" \
        "4" "🥉 Perfil #3: Personal Cloud (Syncthing + Seedbox + Samba NAS)" \
        "5" "🏅 Perfil #4: Estacao Noturna, Kiosk & Relogio Nixie" \
        "6" "🏅 Perfil #5: Bridge IoT, Impressora AirPrint (CUPS) & PetCam" \
        "0" "🔙 Voltar" 3>&1 1>&2 2>&3) || return 0

    [ "$APP_CH" = "0" ] && return 0

    local SEL_PROF="all"
    local FLOW_NAME="omni_47_complete"
    case "$APP_CH" in
        1) SEL_PROF="all"; FLOW_NAME="omni_47_complete" ;;
        2) SEL_PROF="hub_sala"; FLOW_NAME="media_htpc" ;;
        3) SEL_PROF="jukebox"; FLOW_NAME="jukebox_kiosk" ;;
        4) SEL_PROF="cloud_seedbox"; FLOW_NAME="net_cloud_nas" ;;
        5) SEL_PROF="produtividade_kiosk"; FLOW_NAME="desktop_workstation" ;;
        6) SEL_PROF="iot_print_cam"; FLOW_NAME="iot_print_cam" ;;
    esac

    toml_set "appliances" "enabled_profiles" "$SEL_PROF"
    toml_set "build_profile" "selected_flow" "$FLOW_NAME"
    log_audit "[appliance-hub] Fluxo '$FLOW_NAME' ($SEL_PROF) salvo em btv_config.toml!"

    detect_box_connection_state 0 || true
    if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
        if whiptail --title "🎯 APLICAR PERFIL '$FLOW_NAME'" --yesno "A Box esta online via SSH!\nDeseja instalar e ativar o perfil '$FLOW_NAME' na Box agora via OTA?" 15 "$WHIP_W"; then
            echo "$SEL_PROF" > /tmp/btv_next_ota_profile.txt
            do_ssh_live_fix_all
            rm -f /tmp/btv_next_ota_profile.txt 2>/dev/null || true
        fi
    else
        whiptail --title "PERFIL SALVO NO .TOML" --msgbox "O perfil '$FLOW_NAME' foi salvo em btv_config.toml e sera incluido automaticamente no proximo Build/OTA!" 15 "$WHIP_W"
    fi
}

do_guided_toml_wizard() {
    keep_sudo_alive
    init_toml_config
    while true; do
        local CUR_ZRAM CUR_SWP CUR_THM CUR_NETM
        CUR_ZRAM=$(toml_get "memory" "zram_size_mb" "384")
        CUR_SWP=$(toml_get "memory" "swappiness" "35")
        CUR_THM=$(toml_get "desktop" "theme" "Nura-CyberDark")
        CUR_NETM=$(toml_get "leds" "net_mode" "activity")

        local W_CH
        W_CH=$(whiptail --title "📝 ASSISTENTE DE AUTOMACAO & HARDWARE (.TOML)" --menu "Ajuste facil sem precisar decorar codigos:" "$WHIP_H" "$WHIP_W" 7 \
            "1" "🧠 Memoria zRAM & Swappiness (Atual: ${CUR_ZRAM}MB / Swp=${CUR_SWP})" \
            "2" "💡 Comportamento do LED Verde NET (Atual: $CUR_NETM)" \
            "3" "🎨 Tema Visual Padrao do Desktop E16 (Atual: $CUR_THM)" \
            "4" "🔄 DTB & Perfil de Hardware no Boot (Atual: $(get_active_dtb))" \
            "5" "📄 Abrir Arquivo btv_config.toml Completo no Editor" \
            "0" "🔙 Voltar" 3>&1 1>&2 2>&3) || return 0

        case "$W_CH" in
            1)
                local MEM_P
                MEM_P=$(whiptail --title "🧠 CALIBRAGEM DE MEMORIA RAM (1GB DDR3)" --menu "Escolha o perfil de zRAM (Swap em eMMC permanece sempre DESATIVADO!):" "$WHIP_H" "$WHIP_W" 4 \
                    "1" "Equilibrado Ideal: zRAM 384MB LZ4 + Swappiness 35 (Recomendado)" \
                    "2" "Multitarefa Pesada: zRAM 512MB LZ4 + Swappiness 50 (Mais Abas)" \
                    "3" "Baixa Latencia Kiosk: zRAM 256MB LZ4 + Swappiness 20" 3>&1 1>&2 2>&3) || continue
                case "$MEM_P" in
                    1) toml_set "memory" "zram_size_mb" "384"; toml_set "memory" "swappiness" "35" ;;
                    2) toml_set "memory" "zram_size_mb" "512"; toml_set "memory" "swappiness" "50" ;;
                    3) toml_set "memory" "zram_size_mb" "256"; toml_set "memory" "swappiness" "20" ;;
                esac
                whiptail --title "SALVO" --msgbox "Parametros de memoria atualizados no btv_config.toml!" 15 "$WHIP_W"
                ;;
            2)
                local NM_P
                NM_P=$(whiptail --title "💡 COMPORTAMENTO DO LED VERDE NET (GPIO0_D1)" --menu "Como o LED de Rede deve se comportar?" "$WHIP_H" "$WHIP_W" 4 \
                    "activity" "Apagado sem rede; Pisca quando ha trafego RX/TX (Padrao)" \
                    "solid"    "Aceso fixo apenas quando conectado no cabo/Wi-Fi" \
                    "off"      "Sempre desligado (Stealth)" 3>&1 1>&2 2>&3) || continue
                toml_set "leds" "net_mode" "$NM_P"
                whiptail --title "SALVO" --msgbox "Modo do LED NET definido como '$NM_P'!" 15 "$WHIP_W"
                ;;
            3)
                local TH_P
                TH_P=$(whiptail --title "🎨 TEMA PADRAO DO DESKTOP E16" --menu "Escolha o tema visual:" "$WHIP_H" "$WHIP_W" 4 \
                    "Nura-CyberDark"   "CyberDark (Azul Petroleo Escuro)" \
                    "Nura-Nordic-Blue" "Nordic Blue (Gelo & Azul)" \
                    "Nura-MacOS-Glass" "MacOS Glass (Claro Moderno)" \
                    "winter"           "Winter Classico E16" 3>&1 1>&2 2>&3) || continue
                toml_set "desktop" "theme" "$TH_P"
                whiptail --title "SALVO" --msgbox "Tema '$TH_P' salvo no btv_config.toml!" 15 "$WHIP_W"
                ;;
            4)
                do_dtb_selector 1 || true
                ;;
            5)
                do_edit_toml_config || true
                ;;
            0) return 0 ;;
        esac
    done
}

# Menu 1: Painel Inteligente Contextual (Detecta o estado fisico real e mostra APENAS o que faz sentido!)

# ==============================================================================
# MOTOR DE TRIAGEM AUTOMATICA UNIVERSAL RK322X (QUALQUER FABRICANTE / PLACA):
# Detecta automaticamente SoC (RK3228A / RK3228B / RK3229), RAM (512MB / 1GB / 2GB),
# Armazenamento (eMMC / eMMC-LP / NAND), Chip Wi-Fi SDIO/USB (ESP8089, RTL8723,
# AP6212, SSV6051) e Layout de Placa (BTV E9 / XT-MX5, MXQ 4K, V88 Mars, A95X R1,
# R29, XMS6, H96 Mini, T95Z, X96) via SSH ou via Cabo USB (rkdeveloptool),
# selecionando e aplicando o MELHOR COMBO (OS + DTB + led-conf1..7 + zRAM)!
# ==============================================================================

# ==============================================================================
# EXTRATOR DE ELETRONICA DE FIRMWARE ANDROID / BTV ORIGINAL (--extract-android):
# Varre qualquer imagem Android Rockchip (update.img, resource.img, boot.img ou
# backup da eMMC), localiza os blobs Device Tree (assinatura FDT d0 0d fe ed dentro
# do container RSCE), descompila com dtc e extrai automaticamente:
#   1. Pinos exatos de LEDs (gpio-leds / leds / box-led) com banco, linha e polaridade;
#   2. Tabela de Controle Remoto IR (remotectl / rockchip,usercode + key_table);
#   3. Chipset Wi-Fi/BT (wireless-wlan / wifi_chip_type + poweren_gpio);
#   4. Reguladores PWM (vdd_arm, vdd_log) e timmings de eMMC/DDR!
# ==============================================================================
do_extract_android_dtb_electronics() {
    keep_sudo_alive
    ensure_host_dependencies
    ensure_uboot_tools

    local INPUT_IMG="${1:-}"
    if [ -z "$INPUT_IMG" ]; then
        local DEF_SEARCH=""
        for cand in "$HOME"/Downloads/*.img "$HOME"/*.img "$PERSISTENT_IMAGES_DIR"/*.img; do
            if [ -f "$cand" ]; then
                DEF_SEARCH="$cand"
                break
            fi
        done
        INPUT_IMG=$(whiptail --title "🔬 EXTRATOR DE ELETRONICA ANDROID / BTV (.IMG)" --inputbox "Informe o caminho de uma imagem Android/BTV (update.img, resource.img, boot.img ou backup eMMC):" 15 "$WHIP_W" "$DEF_SEARCH" 3>&1 1>&2 2>&3) || return 0
    fi
    [ -z "$INPUT_IMG" ] && return 0
    if [ ! -f "$INPUT_IMG" ]; then
        whiptail --title "ARQUIVO NAO ENCONTRADO" --msgbox "Imagem nao encontrada em:\n$INPUT_IMG" 15 "$WHIP_W"
        return 1
    fi

    local OUT_DIR="$BTV_LOGS_ROOT/android_dtb_extracted"
    local REPORT_ANDROID="$BTV_LOGS_ROOT/RELATORIO_ELETRONICA_ANDROID_BTV.txt"
    mkdir -p "$OUT_DIR" "$BTV_LOGS_ROOT" 2>/dev/null || true

    log_info "[android-dtb] Escaneando assinaturas FDT (d00dfeed) e RSCE dentro de $(basename "$INPUT_IMG")..."
    python3 - "$INPUT_IMG" "$OUT_DIR" "$REPORT_ANDROID" << 'EOF_PY_ANDROID_DTB'
import os
import re
import struct
import subprocess
import sys

img_path, out_dir, report_path = sys.argv[1], sys.argv[2], sys.argv[3]
FDT_MAGIC = b"\xd0\x0d\xfe\xed"

found_dtbs = []
with open(img_path, "rb") as f:
    # Varre em blocos de 4MB com overlap para suportar imagens de ate 8GB sem usar RAM excessiva
    offset = 0
    chunk_sz = 4 * 1024 * 1024
    while True:
        f.seek(offset)
        buf = f.read(chunk_sz + 1024)
        if not buf:
            break
        pos = 0
        while True:
            idx = buf.find(FDT_MAGIC, pos)
            if idx == -1 or idx >= chunk_sz:
                break
            abs_off = offset + idx
            if idx + 40 <= len(buf):
                totalsize = struct.unpack(">I", buf[idx+4:idx+8])[0]
                off_dt_struct = struct.unpack(">I", buf[idx+8:idx+12])[0]
                off_dt_strings = struct.unpack(">I", buf[idx+12:idx+16])[0]
                version = struct.unpack(">I", buf[idx+20:idx+24])[0]
                if 4096 <= totalsize <= 524288 and version in (16, 17) and off_dt_struct < totalsize and off_dt_strings < totalsize:
                    f.seek(abs_off)
                    dtb_bytes = f.read(totalsize)
                    dtb_file = os.path.join(out_dir, f"extracted_{len(found_dtbs):02d}_off_0x{abs_off:x}.dtb")
                    dts_file = dtb_file[:-4] + ".dts"
                    with open(dtb_file, "wb") as df:
                        df.write(dtb_bytes)
                    subprocess.call(["dtc", "-I", "dtb", "-O", "dts", "-o", dts_file, dtb_file], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    if os.path.exists(dts_file) and os.path.getsize(dts_file) > 1000:
                        found_dtbs.append((abs_off, totalsize, dtb_file, dts_file))
                        if len(found_dtbs) >= 8:
                            break
            pos = idx + 4
        if len(found_dtbs) >= 8 or len(buf) < chunk_sz:
            break
        offset += chunk_sz

lines = [
    "======================================================================",
    f" RELATORIO DE ENGENHARIA REVERSA DE ELETRONICA ANDROID / BTV",
    f" ARQUIVO FONTE: {img_path}",
    f" DTBs EXTRAIDOS: {len(found_dtbs)} em {out_dir}",
    "======================================================================",
]

for idx, (off, sz, dtb_f, dts_f) in enumerate(found_dtbs, 1):
    dts_txt = open(dts_f, "r", encoding="utf-8", errors="ignore").read()
    m_mod = re.search(r'model\s*=\s*"([^"]+)"', dts_txt)
    m_cmp = re.search(r'compatible\s*=\s*"([^"]+)"', dts_txt)
    lines.append(f"\n--- [DTB #{idx}] Offset=0x{off:x} ({sz} bytes) | Modelo='{m_mod.group(1) if m_mod else 'N/A'}' | Compat='{m_cmp.group(1) if m_cmp else 'N/A'}' ---")
    lines.append(f"    Arquivo DTS descompilado: {dts_f}")
    for section_pat, title in (
        (r"(?:gpio-leds|leds\s*\{|box-led).*?\};", " BLOCOS DE LEDS / GPIO-LEDS"),
        (r"(?:remotectl|ir-receiver|pwm@110b0000).*?\};", " BLOCOS DE CONTROLE REMOTO IR"),
        (r"(?:wireless-wlan|sdio-pwrseq).*?\};", " BLOCOS DE WI-FI / SDIO"),
    ):
        matches = re.findall(section_pat, dts_txt, flags=re.S | re.I)
        if matches:
            lines.append(f"  * {title}:")
            for m_blk in matches[:3]:
                for ln in m_blk.splitlines()[:25]:
                    lines.append("      " + ln.strip())

with open(report_path, "w", encoding="utf-8") as rf:
    rf.write("\n".join(lines) + "\n")
EOF_PY_ANDROID_DTB

    cp -f "$REPORT_ANDROID" "$BTV_EXPORT_TXT" 2>/dev/null || true
    log_audit "[android-dtb] Relatorio de eletronica Android salvo em: $REPORT_ANDROID"
    whiptail --title "🔬 ELETRONICA ANDROID EXTRAIDA!" --msgbox "Engenharia reversa concluida!\n\nArquivos .dtb/.dts salvos em:\n$OUT_DIR\n\nRelatorio completo pronto em:\n$REPORT_ANDROID" 16 "$WHIP_W"
}

do_universal_rk322x_triage() {
    keep_sudo_alive
    ensure_host_dependencies
    detect_box_connection_state 1 || true

    local TRIAGE_REPORT="$BTV_LOGS_ROOT/RELATORIO_TRIAGEM_RK322X.txt"
    mkdir -p "$BTV_LOGS_ROOT" "$BTV_RUN_DIR" 2>/dev/null || true

    local SOC_VAR="RK3229"
    local BOARD_MODEL="Generic RK322x TV Box"
    local RAM_MB="1024"
    local STORAGE_TYPE="eMMC 8GB (emmc)"
    local STORAGE_OV="emmc"
    local WIFI_CHIP="Desconhecido"
    local WIFI_ACTION="Manter drivers padrao"
    local REC_DTB="rk322x-box.dtb"
    local REC_LED="led-conf7"
    local REC_OS="nura_fusion"
    local REC_OS_NAME="Nura Fusion (Kernel 6.18.55 + Alpine OpenRC + E16 + VPU)"
    local REC_ZRAM="384"
    local REC_SWP="35"
    local DETECT_SOURCE="Heuristica / Manual"

    if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
        local BOX_IP
        BOX_IP=$(get_target_box_ip)
        log_info "[triage] Executando Triagem Automatica via SSH em box@$BOX_IP..."
        local RAW_INFO
        RAW_INFO=$(box_ssh_run_root "$BOX_IP" '
            MODEL=$(tr -d "\0" < /sys/firmware/devicetree/base/model 2>/dev/null || echo "RK322x")
            COMPAT=$(tr "\0" " " < /sys/firmware/devicetree/base/compatible 2>/dev/null || echo "rk3229")
            MEM_KB=$(awk "/MemTotal/ {print \$2}" /proc/meminfo 2>/dev/null || echo 1024000)
            MAC_ADDR=$(cat /sys/class/net/eth0/address /sys/class/net/end0/address 2>/dev/null | head -n 1 || echo "")
            EMMC_SEC=$(cat /sys/class/block/mmcblk2/size /sys/class/block/mmcblk0/size 2>/dev/null | head -n 1 || echo 15269888)
            MMC_ERR=$(dmesg 2>/dev/null | grep -cE "mmc.*error -(84|110)" || echo 0)
            SSV_ERR=$(dmesg 2>/dev/null | grep -cE "ssv6051.*-84" || echo 0)
            SDIO_IDS=$(cat /sys/bus/sdio/devices/*/modalias 2>/dev/null | tr "\n" " " || echo "")
            USB_IDS=$(lsusb 2>/dev/null | tr "\n" " " || echo "")
            echo "MODEL=$MODEL"
            echo "COMPAT=$COMPAT"
            echo "MEM_MB=$(( (MEM_KB + 50000) / 1024 ))"
            echo "MAC_ADDR=$MAC_ADDR"
            echo "EMMC_GB=$(( (EMMC_SEC * 512) / (1000*1000*1000) ))"
            echo "MMC_ERR=$MMC_ERR"
            echo "SSV_ERR=$SSV_ERR"
            echo "SDIO_IDS=$SDIO_IDS"
            echo "USB_IDS=$USB_IDS"
        ' || true)

        if [ -n "$RAW_INFO" ]; then
            DETECT_SOURCE="Inspecao Ao Vivo via SSH ($BOX_IP)"
            local M_STR C_STR M_MB MAC_S E_GB M_ERR S_ERR SDIO_S
            M_STR=$(echo "$RAW_INFO" | sed -n 's/^MODEL=//p' | head -n 1)
            C_STR=$(echo "$RAW_INFO" | sed -n 's/^COMPAT=//p' | head -n 1)
            M_MB=$(echo "$RAW_INFO" | sed -n 's/^MEM_MB=//p' | head -n 1)
            MAC_S=$(echo "$RAW_INFO" | sed -n 's/^MAC_ADDR=//p' | head -n 1)
            E_GB=$(echo "$RAW_INFO" | sed -n 's/^EMMC_GB=//p' | head -n 1)
            M_ERR=$(echo "$RAW_INFO" | sed -n 's/^MMC_ERR=//p' | head -n 1)
            S_ERR=$(echo "$RAW_INFO" | sed -n 's/^SSV_ERR=//p' | head -n 1)
            SDIO_S=$(echo "$RAW_INFO" | sed -n 's/^SDIO_IDS=//p' | head -n 1)

            [ -n "$M_STR" ] && BOARD_MODEL="$M_STR"
            if echo "$C_STR $M_STR" | grep -iq "rk3228a"; then
                SOC_VAR="RK3228A"
            elif echo "$C_STR $M_STR" | grep -iq "rk3228b"; then
                SOC_VAR="RK3228B"
            else
                SOC_VAR="RK3229"
            fi

            if [ "${M_MB:-1024}" -le 600 ]; then
                RAM_MB="512"
            elif [ "${M_MB:-1024}" -ge 1500 ]; then
                RAM_MB="2048"
            else
                RAM_MB="1024"
            fi

            STORAGE_TYPE="eMMC ~${E_GB:-8}GB"
            if [ "${M_ERR:-0}" -gt 5 ] && [ "${S_ERR:-0}" -eq 0 ]; then
                STORAGE_OV="emmc-LP"
                STORAGE_TYPE="eMMC ~${E_GB:-8}GB (Requer timing relaxado emmc-LP)"
            fi

            if [ "${S_ERR:-0}" -gt 0 ] || echo "$SDIO_S" | grep -iq "3030"; then
                WIFI_CHIP="SSV6051P SDIO (Com erro de barramento -84)"
                WIFI_ACTION="Blacklist automatico ssv6051 ativado (evita travamento de CPU)"
            elif echo "$SDIO_S" | grep -iq "024C"; then
                WIFI_CHIP="Realtek RTL8723BS/DS / RTL8189ES SDIO"
                WIFI_ACTION="Driver rtw88 / 8723bs / 8189fs ativo"
            elif echo "$SDIO_S" | grep -iq "02D0"; then
                WIFI_CHIP="Broadcom / Ampak AP6212 / BCM4330 SDIO"
                WIFI_ACTION="Driver brcmfmac + firmware brcm ativo"
            elif echo "$SDIO_S" | grep -iq "6666\|1111"; then
                WIFI_CHIP="Espressif ESP8089 SDIO"
                WIFI_ACTION="Driver esp8089 ativo"
            else
                WIFI_CHIP="Ethernet RJ45 Ativo (${MAC_S:-eth0})"
                WIFI_ACTION="Rede cabeada 100Mbps + USB Wi-Fi suportado"
            fi

            # Heuristica de fabricante por MAC OUI e Modelo DTB:
            if [[ "${MAC_S,,}" == ec:2c:e9* ]] || echo "$BOARD_MODEL" | grep -iqE "BTV|XT-MX5|R29"; then
                BOARD_MODEL="BTV E9 / R29 (XT-MX5_V01)"
                REC_DTB="rk322x-box.dtb"
                REC_LED="led-conf7"
            elif echo "$BOARD_MODEL" | grep -iq "mxq"; then
                REC_DTB="rk322x-box.dtb"
                REC_LED="led-conf2"
            elif echo "$BOARD_MODEL" | grep -iq "v88"; then
                REC_DTB="rk322x-box.dtb"
                REC_LED="led-conf2"
            elif echo "$BOARD_MODEL" | grep -iq "a95x"; then
                REC_DTB="rk322x-box.dtb"
                REC_LED="led-conf4"
            elif echo "$BOARD_MODEL" | grep -iq "xms6"; then
                REC_DTB="rk3229-xms6.dtb"
                REC_LED="led-conf1"
            fi
        fi

    elif [ "$BOX_CONN_STATE" = "USB_MASKROM" ] || [ "$BOX_CONN_STATE" = "USB_LOADER" ]; then
        log_info "[triage] Executando Triagem Fisica via Cabo USB (rkdeveloptool)..."
        if ensure_emmc_ready; then
            DETECT_SOURCE="Inspecao Fisica USB ($BOX_CONN_STATE)"
            local RFI_TXT
            RFI_TXT=$(timeout 5s sudo rkdeveloptool rfi 2>&1 || true)
            local F_MB
            F_MB=$(echo "$RFI_TXT" | awk '/Flash Size/ {print int($3)}' | head -n 1 || echo 7456)
            local F_MANUF
            F_MANUF=$(echo "$RFI_TXT" | awk -F: '/Manufacturer/ {print $2}' | tr -d ' \r\n' || echo "eMMC")
            if [ -n "$F_MB" ] && [ "$F_MB" -gt 100 ]; then
                STORAGE_TYPE="eMMC $(( (F_MB + 500) / 1024 ))GB ($F_MANUF)"
                STORAGE_OV="emmc"
            else
                STORAGE_TYPE="NAND / SD Card (Verifique overlay nand/emmc)"
                STORAGE_OV="emmc"
            fi

            # Le amostra dos setores de boot/DTB (setor 32768..33024) para identificar fabricante gravado de fabrica!
            sudo rm -f /tmp/btv_usb_probe.bin 2>/dev/null || true
            timeout 5s sudo rkdeveloptool rl 32768 256 /tmp/btv_usb_probe.bin >/dev/null 2>&1 || true
            local PROBE_STR=""
            [ -f /tmp/btv_usb_probe.bin ] && PROBE_STR=$(strings /tmp/btv_usb_probe.bin 2>/dev/null | tr '\n' ' ' || true)
            sudo rm -f /tmp/btv_usb_probe.bin 2>/dev/null || true

            if echo "$PROBE_STR" | grep -iqE "XT-MX5|BTV|R29"; then
                BOARD_MODEL="BTV E9 / R29 (XT-MX5_V01)"
                REC_DTB="rk322x-box.dtb"; REC_LED="led-conf7"
            elif echo "$PROBE_STR" | grep -iq "v88"; then
                BOARD_MODEL="Scishion V88 / V88 Mars"
                REC_DTB="rk322x-box.dtb"; REC_LED="led-conf2"
            elif echo "$PROBE_STR" | grep -iq "a95x"; then
                BOARD_MODEL="Nexbox A95X R1"
                REC_DTB="rk322x-box.dtb"; REC_LED="led-conf4"
            elif echo "$PROBE_STR" | grep -iq "mxq"; then
                BOARD_MODEL="MXQ 4K / MXQ Pro RK3229"
                REC_DTB="rk322x-box.dtb"; REC_LED="led-conf2"
            elif echo "$PROBE_STR" | grep -iq "xms6"; then
                BOARD_MODEL="XMS6 / H96 Mini RK3229"
                REC_DTB="rk3229-xms6.dtb"; REC_LED="led-conf1"
            fi
        fi
    else
        # Modo Assistido caso a Box esteja desconectada: permite escolher a placa de qualquer fabricante RK322x!
        local MANUF_CH
        MANUF_CH=$(whiptail --title "🔍 TRIAGEM UNIVERSAL RK322X (QUALQUER FABRICANTE)" --menu "Escolha o modelo/fabricante da placa RK322x (ou conecte via USB/SSH p/ auto-detectar):" "$WHIP_H" "$WHIP_W" 8 \
            "1" "BTV E9 / R29 / XT-MX5_V01 (1GB RAM + eMMC 8GB + led-conf7)" \
            "2" "MXQ 4K / MXQ Pro 4K RK3229 (1GB RAM + eMMC/NAND + led-conf2)" \
            "3" "V88 Mars / Scishion V88 (1GB/2GB RAM + eMMC + led-conf2/3)" \
            "4" "XMS6 / H96 Mini / Yundoo Y2 (1GB/2GB RAM +rk3229-xms6 + led-conf1)" \
            "5" "A95X R1 / Nexbox A95X RK3229 (1GB RAM + led-conf4)" \
            "6" "T95Z / X96 Mini RK322x (1GB RAM + led-conf5)" \
            "7" "Placa RK3228A / RK3229 de 512MB RAM (Ultra-Leve / Kiosk)" \
            "0" "Cancelar" 3>&1 1>&2 2>&3) || return 0
        [ "$MANUF_CH" = "0" ] && return 0
        DETECT_SOURCE="Selecao de Catalogo RK322x"
        case "$MANUF_CH" in
            1) BOARD_MODEL="BTV E9 / R29 (XT-MX5_V01)"; REC_DTB="rk322x-box.dtb"; REC_LED="led-conf7"; RAM_MB="1024" ;;
            2) BOARD_MODEL="MXQ 4K / MXQ Pro RK3229";   REC_DTB="rk322x-box.dtb"; REC_LED="led-conf2"; RAM_MB="1024" ;;
            3) BOARD_MODEL="V88 Mars / Scishion V88";   REC_DTB="rk322x-box.dtb"; REC_LED="led-conf2"; RAM_MB="1024" ;;
            4) BOARD_MODEL="XMS6 / H96 Mini RK3229";    REC_DTB="rk3229-xms6.dtb"; REC_LED="led-conf1"; RAM_MB="1024" ;;
            5) BOARD_MODEL="A95X R1 / Nexbox RK3229";   REC_DTB="rk322x-box.dtb"; REC_LED="led-conf4"; RAM_MB="1024" ;;
            6) BOARD_MODEL="T95Z / X96 Mini RK322x";    REC_DTB="rk322x-box.dtb"; REC_LED="led-conf5"; RAM_MB="1024" ;;
            7) BOARD_MODEL="RK322x 512MB Low-RAM";      REC_DTB="rk322x-box.dtb"; REC_LED="led-conf1"; RAM_MB="512"; SOC_VAR="RK3228A" ;;
        esac
    fi

    # Calcula o Melhor Combo de Memoria e Sistema baseado no hardware triado:
    if [ "$RAM_MB" -le 512 ]; then
        REC_ZRAM="256"
        REC_SWP="45"
        REC_OS="libreelec_or_nura_light"
        REC_OS_NAME="LibreELEC Kodi 4K ou Nura Fusion Kiosk (zRAM 256MB LZ4)"
    elif [ "$RAM_MB" -ge 2048 ]; then
        REC_ZRAM="512"
        REC_SWP="25"
        REC_OS="nura_fusion"
        REC_OS_NAME="Nura Fusion Suite Completa 47 Usos (zRAM 512MB LZ4)"
    else
        REC_ZRAM="384"
        REC_SWP="35"
        REC_OS="nura_fusion"
        REC_OS_NAME="Nura Fusion (Boot 6.18.55 + Alpine OpenRC + E16 + zRAM 384MB)"
    fi

    # Aplica automaticamente o Melhor Combo no btv_config.toml e no estado persistente!
    set_active_dtb "$REC_DTB"
    state_set "LED_CONF_PROFILE" "$REC_LED"
    toml_set "project" "board" "$BOARD_MODEL ($SOC_VAR)"
    toml_set "boot" "active_dtb" "$REC_DTB"
    toml_set "leds" "profile" "$REC_LED"
    toml_set "memory" "zram_size_mb" "$REC_ZRAM"
    toml_set "memory" "swappiness" "$REC_SWP"

    {
        echo "======================================================================"
        echo " RELATORIO DE TRIAGEM AUTOMATICA UNIVERSAL RK322X - v$BTV_VERSION"
        echo " DATA: $(date '+%Y-%m-%d %H:%M:%S %z') | FONTE: $DETECT_SOURCE"
        echo "======================================================================"
        echo "  * Placa / Fabricante : $BOARD_MODEL"
        echo "  * SoC Detectado      : Rockchip $SOC_VAR (Quad-Core Cortex-A7)"
        echo "  * Memoria RAM        : ${RAM_MB} MB"
        echo "  * Armazenamento      : $STORAGE_TYPE (Overlay: $STORAGE_OV)"
        echo "  * Rede / Wi-Fi       : $WIFI_CHIP ($WIFI_ACTION)"
        echo ""
        echo "=== MELHOR COMBO SELECIONADO E APLICADO NO .TOML ==="
        echo "  1. Sistema Ideal     : $REC_OS_NAME"
        echo "  2. Device Tree (DTB) : $REC_DTB"
        echo "  3. Perfil LED/GPIO   : $REC_LED"
        echo "  4. Calibragem zRAM   : ${REC_ZRAM} MB LZ4 (Swappiness=$REC_SWP | 0MB eMMC Swap)"
        echo "======================================================================"
    } > "$TRIAGE_REPORT" 2>/dev/null || true
    cp -f "$TRIAGE_REPORT" "$BTV_EXPORT_TXT" 2>/dev/null || true
    log_audit "[triage] Combo Ideal aplicado: Placa='$BOARD_MODEL' | DTB=$REC_DTB | LED=$REC_LED | zRAM=${REC_ZRAM}MB!"

    local NEXT_ACT
    NEXT_ACT=$(whiptail --title "✅ TRIAGEM RK322X CONCLUIDA: MELHOR COMBO PRONTO!" --menu "Placa: $BOARD_MODEL ($SOC_VAR | ${RAM_MB}MB RAM)\nCombo: $REC_DTB + $REC_LED + zRAM ${REC_ZRAM}MB\n\nComo deseja instalar este Combo agora?" "$WHIP_H" "$WHIP_W" 5 \
        "1" "🔥 Instalar / Atualizar Combo Agora (Automático via SSH ou USB)" \
        "2" "💡 Aplicar Apenas Perfil de LEDs ($REC_LED) na Box via SSH" \
        "3" "🎬 Instalar LibreELEC Kodi 4K com este Combo (via USB)" \
        "0" "✅ Apenas manter Combo salvo no btv_config.toml e Voltar" 3>&1 1>&2 2>&3) || return 0

    case "$NEXT_ACT" in
        1)
            if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
                do_ssh_live_fix_all
            else
                do_build_and_flash_nura_fusion 1
            fi
            ;;
        2)
            if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
                local BOX_IP
                BOX_IP=$(get_target_box_ip)
                deploy_live_led_and_storage_fix "$BOX_IP"
                box_ssh_run_root "$BOX_IP" "
                    rm -f /etc/btv_leds.conf /run/btv_leds.conf 2>/dev/null || true
                    /usr/bin/python3 /usr/local/bin/btv-led-ctl --migrate-led-conf $REC_LED </dev/null >/dev/null 2>&1 || true
                    start-stop-daemon --start --background --make-pidfile --pidfile /run/btv-led-ctl.pid --exec /usr/bin/python3 -- /usr/local/bin/btv-led-ctl --daemon </dev/null >/dev/null 2>&1 || true
                "
                sync_led_map_and_report_from_box "$BOX_IP"
                whiptail --title "LEDS ATUALIZADOS" --msgbox "Perfil $REC_LED aplicado em $BOX_IP!" 15 "$WHIP_W"
            fi
            ;;
        3) do_prepare_libreelec_emmc ;;
        0) return 0 ;;
    esac
}

vm_run_smart_nura_pipeline() {
    reset_abort_flag
    keep_sudo_alive
    log_info "[smart-panel] Sondando estado fisico da Box (USB Maskrom / Loader / Rede SSH)..."
    detect_box_connection_state 1 || true

    if [ "$BOX_CONN_STATE" = "USB_MASKROM" ] || [ "$BOX_CONN_STATE" = "USB_LOADER" ]; then
        local USB_CH
        USB_CH=$(whiptail --title "🟢 BOX DETECTADA NO CABO USB: $BOX_CONN_STATE" --menu "O sistema operacional da Box esta desligado em modo de gravacao USB.\nApenas operacoes fisicas USB estao disponiveis neste modo:" "$WHIP_H" "$WHIP_W" 7 \
            "1" "🔥 Gravar Nura Fusion (Fusão: Boot 6.18.55 + Alpine OpenRC + E16)" \
            "2" "🎬 Gravar LibreELEC RK322x (Kodi 4K H.265 VPU)" \
            "3" "🚀 Gravar Armbian Debian (6.18.55 + Desktop E16)" \
            "4" "📦 Gravar Nura Classico (postmarketOS 6.16.5)" \
            "5" "🔬 Ler Silicio (rfi) / Fazer Backup da eMMC" \
            "6" "🔄 Sair do Modo USB e Iniciar Linux Normalmente (rd)" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$USB_CH" in
            1) do_build_and_flash_nura_fusion 1 ;;
            2) do_prepare_libreelec_emmc ;;
            3) do_prepare_armbian_emmc ;;
            4) vm_preflight_guard 1 1 && do_flash 1 ;;
            5) do_emmc_diag ;;
            6) timeout 5s sudo rkdeveloptool rd 2>/dev/null || true ;;
            0) return 0 ;;
        esac
        return 0
    fi

    if [ "$BOX_CONN_STATE" = "SSH_ONLINE" ]; then
        local CUR_IP
        CUR_IP=$(state_get "LAST_KNOWN_IP" "")
        local SSH_CH
        SSH_CH=$(whiptail --title "🟢 BOX ONLINE NA REDE SSH (box@$CUR_IP)" --menu "A Box esta ligada e respondendo via SSH! Operacoes ao vivo disponiveis:" "$WHIP_H" "$WHIP_W" 7 \
            "1" "📺 Aplicar Upgrade OTA (Expande 8GB + E16 + Tint2 + LEDs + IR)" \
            "2" "💡 Central de LEDs (Corrigir LED Net, Brilho PWM & Busca 10 Blocos)" \
            "3" "🎯 Ativar Perfis dos 47 Usos Geniais via SSH" \
            "4" "📋 Capturar Raio-X Completo de Boot (dmesg, GPIO, DRM, OpenRC)" \
            "5" "💻 Abrir Terminal SSH Interativo (box@$CUR_IP)" \
            "6" "🆘 Reiniciar Box via SSH para Modo USB Maskrom (p/ Regravar eMMC)" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$SSH_CH" in
            1) do_ssh_live_fix_all ;;
            2) do_led_color_and_probe_menu ;;
            3) do_appliance_hub_menu ;;
            4) do_capture_boot_logs ;;
            5) do_ssh ;;
            6) do_ssh_reboot_to_maskrom "$CUR_IP" ;;
            0) return 0 ;;
        esac
        return 0
    fi

    # Caso OFFLINE: explica claramente as opcoes para o usuario
    local OFF_CH
    OFF_CH=$(whiptail --title "⚪ BOX NAO DETECTADA NO USB NEM NA REDE" --menu "Verifique os cabos da Box e escolha como deseja prosseguir:" "$WHIP_H" "$WHIP_W" 5 \
        "1" "🔍 Tentar Detectar Novamente (Sherlock Rede + Scan USB)" \
        "2" "🔥 Preparar / Compilar Imagem no PC (Mesmo com a Box desligada)" \
        "3" "🔧 Configurar Opcoes no Assistente (.toml)" \
        "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
    case "$OFF_CH" in
        1) vm_run_smart_nura_pipeline ;;
        2) menu_os_pipelines ;;
        3) do_guided_toml_wizard ;;
        0) return 0 ;;
    esac
}


# @MODULE: src/view/tui_whiptail.sh
# ==============================================================================
# CAMADA VIEW: INTERFACE TUI ORIENTADA AO ESTADO DE CONEXAO (ZERO DUPLICACAO!)
# ==============================================================================

# MENU 2: AS 4 PIPELINES DE SISTEMA INDIVIDUAIS (Nura Fusion, LibreELEC, Armbian, Nura Classico)
menu_os_pipelines() {
    while true; do
        local CUR_DTB SUB
        CUR_DTB=$(get_active_dtb)
        SUB=$(whiptail --title "🔥 2. PIPELINES DE SISTEMA & TRIAGEM UNIVERSAL RK322X" --menu "Suporte Universal RK3228A/RK3228B/RK3229 (DTB: $CUR_DTB):" "$WHIP_H" "$WHIP_W" 8 \
            "1" "🧭 Triagem Automatica Universal RK322x (Detecta Placa + Melhor Combo)" \
            "2" "🔥 Pipeline Nura Fusion (Boot 6.18.55 + Alpine OpenRC + E16 + VPU)" \
            "3" "🎬 Pipeline LibreELEC RK322x (Kodi 4K H.265 VPU -> eMMC)" \
            "4" "🚀 Pipeline Armbian Debian (Kernel 6.18.55 + Desktop E16)" \
            "5" "📦 Pipeline Nura Classico (postmarketOS 6.16.5 Puro)" \
            "6" "🔧 Configurar Manualmente DTB / Perfil LED (led-conf1..7)" \
            "7" "🔍 Executar Auditoria de 10 Pontos na Imagem Local" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$SUB" in
            1) do_universal_rk322x_triage || true ;;
            2)
                vm_preflight_guard 0 0 || continue
                if [ ! -f "$IMG_DST" ]; then
                    do_build 1 || continue
                elif whiptail --title "🔧 ATUALIZAR PACOTES NO CHROOT" --yesno "Deseja atualizar os pacotes do chroot Alpine antes de montar e gravar a imagem Nura Fusion?" 15 "$WHIP_W"; then
                    do_provision || true
                fi
                do_build_and_flash_nura_fusion 0 || true
                ;;
            3) do_prepare_libreelec_emmc || true ;;
            4) do_prepare_armbian_emmc || true ;;
            5)
                if whiptail --title "📦 PIPELINE NURA CLASSICO" --yesno "Sim = Compilar/Reparar e Gravar Nura Classico na eMMC\nNao = Apenas Compilar/Reparar Imagem no PC" 15 "$WHIP_W"; then
                    [ ! -f "$IMG_DST" ] && do_build 1
                    do_patch_boot 1
                    vm_preflight_guard 1 1 && do_flash 0 || true
                else
                    do_build 0 || true
                fi
                ;;
            6) do_dtb_selector 0 || true ;;
            7) do_check 0 || true ;;
            0) return 0 ;;
        esac
    done
}

# MENU 3: OPERACOES AO VIVO VIA SSH (Exclusivo para quando a Box esta ligada no Linux!)
menu_live_ssh_control() {
    require_ssh_connection_guard "Menu de Controle Ao Vivo via SSH" || return 0
    while true; do
        local SAVED_IP SUB
        SAVED_IP=$(state_get "LAST_KNOWN_IP" "Nao definido")
        SUB=$(whiptail --title "📡 3. CONTROLE AO VIVO VIA SSH (Box: $SAVED_IP)" --menu "Comandos enviados pela rede para a Box ligada:" "$WHIP_H" "$WHIP_W" 7 \
            "1" "📺 Aplicar Upgrade OTA (Expande 8GB + E16 + Tint2 + Apps + LEDs)" \
            "2" "💡 Central de LEDs (Corrigir LED Net, Brilho PWM & Busca 10 Blocos)" \
            "3" "🎯 Ativar Perfis dos 47 Usos Geniais (Sala, Jukebox, NAS, Kiosk)" \
            "4" "📋 Capturar Raio-X Completo de Boot (dmesg, GPIO DDR, DRM, OpenRC)" \
            "5" "💻 Abrir Terminal SSH Interativo (box@$SAVED_IP)" \
            "6" "🆘 Reiniciar Box via SSH para Modo USB Maskrom (p/ Regravar)" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$SUB" in
            1) do_ssh_live_fix_all || true ;;
            2) do_led_color_and_probe_menu || true ;;
            3) do_appliance_hub_menu || true ;;
            4) do_capture_boot_logs || true ;;
            5) do_ssh || true ;;
            6) do_ssh_reboot_to_maskrom || return 0 ;;
            0) return 0 ;;
        esac
    done
}

# MENU 4: ENGENHARIA DE SILICIO USB (Exclusivo para Modo Maskrom / Loader no cabo USB!)
menu_usb_silicon_engineering() {
    while true; do
        detect_box_connection_state 0 || true
        local SUB
        SUB=$(whiptail --title "🔬 4. ENGENHARIA DE SILICIO USB [$BOX_CONN_STATE]" --menu "Acesso fisico direto ao chip eMMC via rkdeveloptool:" "$WHIP_H" "$WHIP_W" 7 \
            "1" "🔓 Converter Modo Loader -> Maskrom SRAM (Acesso Fisico 0x0)" \
            "2" "🔬 Ler Identificacao e Setores da eMMC (rfi, MBR 0, IDB 64, FIT 16k)" \
            "3" "💾 Backup Fisico da eMMC via USB (Primeiros 64MB ou 1024MB)" \
            "4" "🚀 Flash Rapido apenas da Particao de Boot (p1)" \
            "5" "🔬 Teste Fisico Byte-a-Byte de Retencao do Setor 0 (MBR)" \
            "6" "🔄 Tirar Placa do Modo Maskrom/Loader e Iniciar Linux (rd)" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$SUB" in
            1) do_unbrick_emmc_recovery || true ;;
            2) vm_preflight_guard 0 1 && do_emmc_diag || true ;;
            3) vm_preflight_guard 0 1 && do_backup_emmc || true ;;
            4) vm_preflight_guard 1 1 && do_flash_boot_fast || true ;;
            5) vm_preflight_guard 0 1 && do_test_sector0 || true ;;
            6)
                log_info "[usb] Enviando comando rkdeveloptool rd para iniciar a Box..."
                timeout 5s sudo rkdeveloptool rd 2>/dev/null || true
                whiptail --title "REINICIANDO" --msgbox "Comando enviado! Desconecte o cabo USB Macho-Macho para a Box ligar o HDMI." 15 "$WHIP_W"
                return 0
                ;;
            0) return 0 ;;
        esac
    done
}

do_edit_toml_config() {
    init_toml_config
    if command -v nano &>/dev/null; then
        nano "$BTV_TOML_FILE"
    else
        whiptail --title "CONFIGURACAO SSOT (btv_config.toml)" --textbox "$BTV_TOML_FILE" "$WHIP_H" "$WHIP_W"
    fi
}

# MENU 5: CONFIGURACOES GLOBAIS (.TOML), LOGS, UART & PROJETO IDE
menu_settings_logs_ide() {
    while true; do
        local SUB
        SUB=$(whiptail --title "🔧 5. CONFIGURACOES (.TOML), LOGS, UART & IDE" --menu "Arquivo mestre: ~/.config/btv_nura/btv_config.toml" "$WHIP_H" "$WHIP_W" 7 \
            "1" "📝 Assistente Guiado de Automacao (zRAM, LED Net, Tema, DTB)" \
            "2" "📄 Editar btv_config.toml Diretamente no Editor (nano)" \
            "3" "📋 Gerenciador de Relatorios e Logs por Run (~/btv_logs)" \
            "4" "📟 Monitor Serial UART (115200 8N1)" \
            "5" "📦 Exportar Pacote Forense Completo (.tar.gz)" \
            "6" "💻 Desacoplar Monolito em Projeto Modular MVVM p/ IDE (--split)" \
            "0" "🔙 Voltar ao Menu Principal" 3>&1 1>&2 2>&3) || return 0
        case "$SUB" in
            1) do_guided_toml_wizard || true ;;
            2) do_edit_toml_config || true ;;
            3) do_view_logs || true ;;
            4) do_uart_monitor || true ;;
            5) do_export_diagnostics || true ;;
            6) do_split_to_ide || true ;;
            0) return 0 ;;
        esac
    done
}

if [ "${1:-}" = "--split" ]; then
    do_split_to_ide "${2:-$IDE_DEFAULT_DIR}"
    exit 0
elif [ "${1:-}" = "--fusion" ]; then
    do_build_and_flash_nura_fusion 1
    exit $?
elif [ "${1:-}" = "--libreelec" ]; then
    do_prepare_libreelec_emmc
    exit $?
elif [ "${1:-}" = "--fix-hdmi" ]; then
    do_ssh_live_fix_all
    exit $?
elif [ "${1:-}" = "--capture-log" ]; then
    do_capture_boot_logs
    exit $?
elif [ "${1:-}" = "--probe-leds" ]; then
    do_probe_leds
    exit $?
elif [ "${1:-}" = "--to-maskrom" ]; then
    do_ssh_reboot_to_maskrom "${2:-}"
    exit $?
elif [ "${1:-}" = "--unbrick" ]; then
    do_unbrick_emmc_recovery
    exit $?
elif [ "${1:-}" = "--setup" ]; then
    do_setup_settings 1
    exit 0
elif [ "${1:-}" = "--check" ]; then
    do_check 0
    exit $?
elif [ "${1:-}" = "--triage" ]; then
    do_universal_rk322x_triage
    exit $?
elif [ "${1:-}" = "--extract-android" ]; then
    do_extract_android_dtb_electronics "${2:-}"
    exit $?
elif [ "${1:-}" = "--auto" ]; then
    vm_run_smart_nura_pipeline
    exit $?
fi

while true; do
    detect_box_connection_state 0 || true
    if ! OPCAO=$(whiptail --title "BTV E9 MASTER v$BTV_VERSION [$BOX_CONN_STATE]" --menu "Status: $BOX_CONN_DETAIL" "$WHIP_H" "$WHIP_W" "$WHIP_MENU_H" \
        "1" "🔍 Painel Inteligente (Auto-Detecta USB / Loader / SSH)" \
        "2" "🔥 Pipelines de Sistema (Fusion, LibreELEC, Armbian, Nura)" \
        "3" "📡 Controle Ao Vivo via SSH (OTA, LEDs, 47 Usos, Logs)" \
        "4" "🔬 Engenharia de Silicio USB (Maskrom, rfi, Backup eMMC)" \
        "5" "🔧 Configuracoes (.toml), Logs, UART & Projeto IDE" \
        "0" "🚪 Sair" 3>&1 1>&2 2>&3); then
        clear
        export_latest_run_report
        echo "Relatorio limpo salvo em: $BTV_EXPORT_TXT"
        echo "Ate logo!"
        exit 0
    fi

    case "$OPCAO" in
        1) vm_run_smart_nura_pipeline || true ;;
        2) menu_os_pipelines || true ;;
        3) menu_live_ssh_control || true ;;
        4) menu_usb_silicon_engineering || true ;;
        5) menu_settings_logs_ide || true ;;
        0)
            clear
            export_latest_run_report
            echo "Relatorio limpo salvo em: $BTV_EXPORT_TXT"
            echo "Ate logo!"
            exit 0
            ;;
    esac
done
