use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use chrono::Utc;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Builder, Header};
use walkdir::WalkDir;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_ssh_command, stream_bytes_ssh};
use crate::stage::render_to_dir;

pub const BACKUP_SNAPSHOT_ITEMS: &str = "\
etc/linuxbox etc/btv etc/X11 etc/chrony etc/NetworkManager/conf.d etc/asound.conf etc/sysctl.conf \
extlinux/extlinux.conf boot/extlinux/extlinux.conf \
etc/init.d/box-performance etc/init.d/ir-remote etc/init.d/leds-early etc/init.d/boot-ready \
etc/init.d/btv-performance etc/init.d/btv-ir-remote etc/init.d/btv-leds-early etc/init.d/btv-boot-ready \
usr/local/bin/account-hub usr/local/bin/app-menu usr/local/bin/appliance-ctl usr/local/bin/autologin \
usr/local/bin/enter-loader usr/local/bin/expand-rootfs usr/local/bin/hdmi-init usr/local/bin/hw-probe usr/local/bin/ir-mouse-daemon \
usr/local/bin/led-ctl usr/local/bin/linuxtv-init usr/local/bin/linuxtv-setup usr/local/bin/mode-switch \
usr/local/bin/open-url usr/local/bin/settings-gui usr/local/bin/start-desktop usr/local/bin/start-linuxtv \
usr/local/bin/streaming-validator usr/local/bin/theme-switcher usr/local/bin/web-hub \
usr/local/bin/btv-autologin usr/local/bin/btv-start-desktop usr/local/bin/btv-open-url \
usr/local/bin/btv-hdmi-init usr/local/bin/btv-led-ctl usr/local/bin/btv-web-hub \
usr/local/bin/btv-ir-mouse-daemon usr/local/bin/btv-theme-switcher \
usr/local/bin/btv-streaming-validator usr/local/bin/btv-expand-rootfs usr/local/bin/btv-appliance-ctl \
usr/local/bin/btv-settings-gui usr/local/bin/btv-app-menu usr/local/bin/btv-account-hub \
usr/local/bin/btv-mode-switch usr/local/bin/btv-start-linuxtv usr/local/bin/btv-linuxtv-init usr/local/bin/btv-linuxtv-setup";

#[derive(Debug, Clone)]
pub struct OtaOptions {
    pub skip_packages: bool,
    pub backup: bool,
    pub force_x_restart: bool,
}

impl Default for OtaOptions {
    fn default() -> Self {
        Self {
            skip_packages: false,
            backup: true,
            force_x_restart: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OtaManifest {
    pub version: String,
    pub board: String,
    pub profiles: Vec<String>,
    pub manifest_sha256: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ManifestDiff {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub unchanged: usize,
    pub x11_changed: bool,
}

#[derive(Debug, Clone)]
pub struct OtaRunResult {
    pub host: String,
    pub backup_path: Option<String>,
    pub stdout: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn compute_stage_manifest(ctx: &AppContext, rootfs_dir: &Path) -> Result<OtaManifest> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(rootfs_dir).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry.path().strip_prefix(rootfs_dir)?;
        let rel_unix = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
        if rel_unix == "/etc/linuxbox/manifest.json" {
            continue;
        }
        let data = fs::read(entry.path())
            .with_context(|| format!("Reading staged file '{}'", entry.path().display()))?;
        files.insert(rel_unix, sha256_hex(&data));
    }

    let mut summary = String::new();
    let _ = writeln!(summary, "edition={}", ctx.plan.effective_edition_id());
    let _ = writeln!(summary, "board={}", ctx.board.id);
    let _ = writeln!(summary, "profiles={}", ctx.config.profiles.join(","));
    for (k, v) in &files {
        let _ = writeln!(summary, "{k}:{v}");
    }

    Ok(OtaManifest {
        version: env!("CARGO_PKG_VERSION").to_string(),
        board: ctx.board.id.clone(),
        profiles: ctx.config.profiles.clone(),
        manifest_sha256: sha256_hex(summary.as_bytes()),
        files,
    })
}

fn path_touches_x11_session(path: &str) -> bool {
    path.ends_with("/.xinitrc")
        || path.ends_with("/Xwrapper.config")
        || path.ends_with("/00-keyboard.conf")
        || path.ends_with("/autologin")
        || path.ends_with("/start-desktop")
}

pub fn diff_manifests(remote: Option<&OtaManifest>, local: &OtaManifest) -> ManifestDiff {
    let mut diff = ManifestDiff::default();
    let Some(rem) = remote else {
        diff.added = local.files.keys().cloned().collect();
        diff.x11_changed = diff.added.iter().any(|p| path_touches_x11_session(p));
        return diff;
    };

    for (path, local_hash) in &local.files {
        match rem.files.get(path) {
            None => {
                if path_touches_x11_session(path) {
                    diff.x11_changed = true;
                }
                diff.added.push(path.clone());
            }
            Some(rem_hash) if rem_hash != local_hash => {
                if path_touches_x11_session(path) {
                    diff.x11_changed = true;
                }
                diff.modified.push(path.clone());
            }
            Some(_) => {
                diff.unchanged += 1;
            }
        }
    }
    diff
}

fn build_apply_ota_script(ctx: &AppContext, opts: &OtaOptions) -> String {
    let user = &ctx.config.device.user;
    let hostname = &ctx.config.device.hostname;
    let alp_req = ctx.plan.packages.alpine_required.join(" ");
    let alp_opt = ctx.plan.packages.alpine_optional.join(" ");
    let deb_req = ctx.plan.packages.debian_required.join(" ");
    let deb_opt = ctx.plan.packages.debian_optional.join(" ");
    let svc_sysinit = ctx.plan.openrc.sysinit.join(" ");
    let svc_boot = ctx.plan.openrc.boot.join(" ");
    let svc_default = ctx.plan.openrc.default.join(" ");
    let blacklist_mods = ctx.plan.board.wifi.blacklist_modules.join(" ");
    let mirror = &ctx.sources.rootfs.mirror;
    let branch = &ctx.sources.rootfs.branch;
    let host_epoch = Utc::now().timestamp();
    let host_utc = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let skip_pkgs = if opts.skip_packages { 1 } else { 0 };
    let do_backup = if opts.backup { 1 } else { 0 };
    let force_x = if opts.force_x_restart { 1 } else { 0 };
    let has_linuxtv = if ctx.config.profiles.iter().any(|p| p == "linuxtv") { 1 } else { 0 };
    let cma_mb = ctx.board.boot.cma_mb;
    let backup_items = BACKUP_SNAPSHOT_ITEMS;
    let kodi_host = &linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_host;
    let kodi_port = linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_port;

    format!(
        r#"#!/bin/sh
set -u
umask 022
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
STAGE="/tmp/linuxbox_ota/rootfs"
LOCK_DIR="/run/linuxbox-ota.lock"
LINUXBOX_USER="{user}"
LINUXBOX_HOST="{hostname}"
HOST_EPOCH="{host_epoch}"
HOST_UTC="{host_utc}"
SKIP_PKGS="{skip_pkgs}"
DO_BACKUP="{do_backup}"
FORCE_X_RESTART="{force_x}"
HAS_LINUXTV="{has_linuxtv}"
LINUXBOX_CMA_MB="{cma_mb}"

cleanup_ota() {{
    rm -rf "$LOCK_DIR" /tmp/linuxbox_ota 2>/dev/null || true
}}
trap cleanup_ota EXIT

if ! mkdir "$LOCK_DIR" 2>/dev/null; then
    OLD_PID=$(cat "$LOCK_DIR/pid" 2>/dev/null || true)
    if [ -n "$OLD_PID" ] && kill -0 "$OLD_PID" 2>/dev/null; then
        echo "[OTA_LOCK_BUSY] outro OTA em execucao (pid=$OLD_PID)" >&2
        exit 1
    fi
    rm -rf "$LOCK_DIR" 2>/dev/null || true
    mkdir "$LOCK_DIR"
fi
echo "$$" > "$LOCK_DIR/pid"

ps_all() {{
    ps -eo "$@" 2>/dev/null || ps -o "$@" 2>/dev/null
}}

WAS_LINUXTV=0
CUR_MODE=$(cat /run/linuxbox-session-mode /run/btv-session-mode 2>/dev/null | head -n1 | tr -d ' \t\r\n')
if [ "$CUR_MODE" = "linuxtv" ] || pidof kodi-gbm >/dev/null 2>&1 || pidof kodi.bin >/dev/null 2>&1; then
    WAS_LINUXTV=1
fi

for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [ -f "$g" ] && echo "performance" > "$g" 2>/dev/null || true
done

mount -o remount,rw / 2>/dev/null || true

mkdir -p /var/backups/linuxbox
if [ -s /var/backups/btv/emmc_bootloader_4mb_orig.img ] && [ ! -s /var/backups/linuxbox/emmc_bootloader_4mb_orig.img ]; then
    cp -p /var/backups/btv/emmc_bootloader_4mb_orig.img /var/backups/linuxbox/emmc_bootloader_4mb_orig.img 2>/dev/null || true
fi

if [ "$DO_BACKUP" -eq 1 ]; then
    BACKUP_PATH="/var/backups/linuxbox/pre_$(date -u +%Y%m%d_%H%M%S 2>/dev/null || echo 0).tar.gz"
    ITEMS=""
    for p in {backup_items}; do
        [ -e "/$p" ] && ITEMS="$ITEMS $p"
    done
    if [ -n "$ITEMS" ]; then
        tar -czf "$BACKUP_PATH" -C / $ITEMS 2>/dev/null || true
        echo "[OTA_BACKUP_PATH] $BACKUP_PATH"
    fi
    BCOUNT=0
    for bf in $(ls -1t /var/backups/linuxbox/pre_*.tar.gz /var/backups/btv/pre_*.tar.gz 2>/dev/null); do
        BCOUNT=$((BCOUNT + 1))
        [ "$BCOUNT" -gt 3 ] && rm -f "$bf" 2>/dev/null || true
    done
fi

for bmod in {blacklist_mods}; do
    rmmod "$bmod" 2>/dev/null || modprobe -r "$bmod" 2>/dev/null || true
done
for pfile in /run/btv-led-ctl.pid /run/btv-web-hub.pid /run/linuxbox-led-ctl.pid /run/linuxbox-web-hub.pid /run/linuxbox-ir-mouse.pid; do
    start-stop-daemon --stop --pidfile "$pfile" 2>/dev/null || true
done
for old_svc in btv-ir-remote btv-boot-ready btv-performance btv-leds-early ir-remote boot-ready; do
    [ -x "/etc/init.d/$old_svc" ] && "/etc/init.d/$old_svc" stop >/dev/null 2>&1 || true
done

echo ">>> [1/6] Instalando binarios e scripts em /usr/local/bin..."
mkdir -p /usr/local/bin /usr/local/lib /usr/local/src/linuxbox /etc/linuxbox /etc/init.d /etc/conf.d /etc/security/limits.d /etc/profile.d /etc/elogind/logind.conf.d /etc/X11/xorg.conf.d /etc/firefox/policies /etc/rc_keymaps /etc/modprobe.d /etc/modules-load.d /etc/udev/rules.d /etc/NetworkManager/conf.d /etc/NetworkManager/system-connections /etc/polkit-1/rules.d /etc/chrony /etc/nftables.d /var/lib/chrony /var/lib/misc /etc/dnsmasq.d /etc/sudoers.d /usr/share/backgrounds
rm -f /usr/local/bin/linuxbox-daemon 2>/dev/null || true
cp -rf "$STAGE/usr/local/bin/." /usr/local/bin/ 2>/dev/null || true
if [ -d "$STAGE/usr/local/src/linuxbox" ]; then
    cp -rf "$STAGE/usr/local/src/linuxbox/." /usr/local/src/linuxbox/ 2>/dev/null || true
    chown -R root:root /usr/local/src/linuxbox 2>/dev/null || true
    chmod 644 /usr/local/src/linuxbox/* 2>/dev/null || true
fi
for lb_bin in account-hub app-menu appliance-ctl autologin enter-loader expand-rootfs hdmi-init hw-probe ir-mouse-daemon irq-balance led-ctl linuxbox-daemon linuxtv-init linuxtv-setup mode-switch open-url settings-gui start-desktop start-linuxtv streaming-validator theme-switcher tty-splash web-hub; do
    [ -e "/usr/local/bin/$lb_bin" ] && chown root:root "/usr/local/bin/$lb_bin" && chmod 755 "/usr/local/bin/$lb_bin" 2>/dev/null || true
done
if [ -f /usr/local/lib/libbtv-wvcompat.so ] && [ ! -e /usr/local/lib/liblinuxbox-wvcompat.so ]; then
    ln -sfn /usr/local/lib/libbtv-wvcompat.so /usr/local/lib/liblinuxbox-wvcompat.so 2>/dev/null || true
fi
if [ -d /usr/local/lib/btv-ffmpeg-v4l2request ] && [ ! -e /usr/local/lib/linuxbox-ffmpeg-v4l2request ]; then
    ln -sfn /usr/local/lib/btv-ffmpeg-v4l2request /usr/local/lib/linuxbox-ffmpeg-v4l2request 2>/dev/null || true
fi
rm -f /usr/local/bin/btv-* 2>/dev/null || true

if [ -x /usr/local/bin/expand-rootfs ]; then
    /usr/bin/python3 /usr/local/bin/expand-rootfs 2>/dev/null || true
fi

echo ">>> [2/6] Aplicando configuracoes SSOT (runtime.env, leds.conf, ir-actions.json, asound.conf, X11, desktop)..."
echo "$LINUXBOX_HOST" > /etc/hostname
hostname "$LINUXBOX_HOST" 2>/dev/null || true
cp -rf "$STAGE/etc/linuxbox/." /etc/linuxbox/ 2>/dev/null || true
cp -rf "$STAGE/etc/firefox/." /etc/firefox/ 2>/dev/null || true
cp -rf "$STAGE/etc/X11/." /etc/X11/ 2>/dev/null || true
cp -rf "$STAGE/etc/rc_keymaps/." /etc/rc_keymaps/ 2>/dev/null || true
cp -rf "$STAGE/etc/modprobe.d/." /etc/modprobe.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/modules-load.d/." /etc/modules-load.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/udev/." /etc/udev/ 2>/dev/null || true
cp -rf "$STAGE/etc/NetworkManager/." /etc/NetworkManager/ 2>/dev/null || true
rm -f /etc/NetworkManager/conf.d/10-btv-wifi.conf \
      /etc/NetworkManager/conf.d/10-btv-wifi-dhcp.conf \
      /etc/NetworkManager/system-connections/btv-eth0.nmconnection \
      /etc/nftables.d/60_btv_appliance.nft \
      /etc/modprobe.d/btv-rk3229.conf \
      /etc/modules-load.d/btv-rk3229.conf \
      /etc/modprobe.d/linuxbox-rk3229.conf \
      /etc/modules-load.d/linuxbox-rk3229.conf \
      /etc/X11/xorg.conf.d/20-rockchip-display.conf \
      /etc/polkit-1/rules.d/50-btv-desktop.rules 2>/dev/null || true
[ -s /etc/linuxbox/runtime.env ] && rm -rf /etc/btv 2>/dev/null || true
[ -d "$STAGE/etc/polkit-1/rules.d" ] && cp -rf "$STAGE/etc/polkit-1/rules.d/." /etc/polkit-1/rules.d/ 2>/dev/null || true
[ -d "$STAGE/etc/elogind/logind.conf.d" ] && cp -rf "$STAGE/etc/elogind/logind.conf.d/." /etc/elogind/logind.conf.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/chrony/." /etc/chrony/ 2>/dev/null || true
[ -d "$STAGE/etc/nftables.d" ] && cp -rf "$STAGE/etc/nftables.d/." /etc/nftables.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/conf.d/." /etc/conf.d/ 2>/dev/null || true
[ -d "$STAGE/etc/security/limits.d" ] && cp -rf "$STAGE/etc/security/limits.d/." /etc/security/limits.d/ 2>/dev/null || true
[ -d "$STAGE/etc/profile.d" ] && cp -rf "$STAGE/etc/profile.d/." /etc/profile.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/sysctl.conf" /etc/sysctl.conf 2>/dev/null || true
[ -f "$STAGE/etc/asound.conf" ] && cp -f "$STAGE/etc/asound.conf" /etc/asound.conf 2>/dev/null || true
[ -d "$STAGE/usr/share/pixmaps" ] && cp -rf "$STAGE/usr/share/pixmaps/." /usr/share/pixmaps/ 2>/dev/null || true
[ -d "$STAGE/usr/share/applications" ] && cp -rf "$STAGE/usr/share/applications/." /usr/share/applications/ 2>/dev/null || true
rm -f /usr/share/applications/*-nura-*.desktop /usr/share/pixmaps/nura_*.svg 2>/dev/null || true

chown -R root:root /etc/linuxbox /etc/X11 /etc/firefox /etc/chrony /etc/nftables.d /etc/NetworkManager/system-connections /etc/polkit-1/rules.d /etc/elogind/logind.conf.d /etc/security/limits.d /etc/profile.d 2>/dev/null || true
chown root:root /etc/asound.conf /etc/sysctl.conf /etc/NetworkManager/conf.d/10-linuxbox-wifi.conf /etc/modprobe.d/linuxbox.conf /etc/modules-load.d/linuxbox.conf 2>/dev/null || true
chmod 700 /etc/NetworkManager/system-connections 2>/dev/null || true
chmod 600 /etc/NetworkManager/system-connections/*.nmconnection 2>/dev/null || true
chmod 644 /etc/linuxbox/leds.conf /etc/linuxbox/runtime.env /etc/linuxbox/constants.json /etc/linuxbox/i18n.json /etc/linuxbox/linuxbox-leds-overlay.dts /etc/linuxbox/ir-actions.json /etc/linuxbox/irq-policy.conf /etc/linuxbox/default-mode /etc/linuxbox/manifest.json /etc/linuxbox/profiles.json /etc/linuxbox/sources.json /etc/modprobe.d/linuxbox.conf /etc/modules-load.d/linuxbox.conf /etc/chrony/chrony.conf /etc/nftables.d/60_linuxbox_appliance.nft /etc/NetworkManager/conf.d/10-linuxbox-wifi.conf /etc/polkit-1/rules.d/*.rules /etc/elogind/logind.conf.d/*.conf /etc/security/limits.d/*.conf /etc/profile.d/*.sh /etc/asound.conf /etc/sysctl.conf /etc/locale.conf /etc/vconsole.conf 2>/dev/null || true
chmod 755 /etc/X11 /etc/X11/xorg.conf.d /etc/linuxbox /etc/linuxbox/xinitrc /etc/firefox /etc/firefox/policies \
          /etc/init.d /etc/udev /etc/udev/rules.d /etc/rc_keymaps /etc/modprobe.d \
          /etc/modules-load.d /etc/NetworkManager /etc/NetworkManager/conf.d /etc/polkit-1 /etc/polkit-1/rules.d /etc/elogind /etc/elogind/logind.conf.d /etc/security /etc/security/limits.d /etc/profile.d /etc/chrony /etc/nftables.d /etc/conf.d \
          /usr/local/bin /usr/share/pixmaps /usr/share/applications /usr/share/backgrounds 2>/dev/null || true

if [ ! -s /usr/share/backgrounds/nura_cyber_hd.ppm ] && command -v python3 >/dev/null 2>&1; then
    python3 - /usr/share/backgrounds/nura_cyber_hd.ppm << 'EOF_WALL' 2>/dev/null || true
import sys
out = sys.argv[1]
w, h = 640, 360
with open(out, "wb") as f:
    f.write(b"P6\n640 360\n255\n")
    buf = bytearray(w * h * 3)
    idx = 0
    for y in range(h):
        for x in range(w):
            r = int(10 + (y / h) * 14)
            g = int(16 + (x / w) * 28 + (y / h) * 18)
            b = int(32 + (x / w) * 55 + (y / h) * 35)
            if x % 40 == 0 or y % 40 == 0:
                r = min(255, r + 8)
                g = min(255, g + 14)
                b = min(255, b + 22)
            buf[idx] = r
            buf[idx + 1] = g
            buf[idx + 2] = b
            idx += 3
    f.write(buf)
EOF_WALL
fi
chmod 644 /usr/share/backgrounds/nura_cyber_hd.ppm 2>/dev/null || true
[ -x /usr/local/bin/theme-switcher ] && /usr/local/bin/theme-switcher --ensure-only >/dev/null 2>&1 || true
chmod -R a+rX /usr/share/e16/themes 2>/dev/null || true

[ -x /usr/local/bin/led-ctl ] && /usr/bin/python3 /usr/local/bin/led-ctl --busy >/dev/null 2>&1 || true

if ! grep -q "^$LINUXBOX_USER:" /etc/passwd 2>/dev/null; then
    if grep -q "^tvbox:" /etc/passwd 2>/dev/null; then
        sed -i "s|^tvbox:|${{LINUXBOX_USER}}:|g; s|/home/tvbox|/home/${{LINUXBOX_USER}}|g" /etc/passwd 2>/dev/null || true
        [ -f /etc/shadow ] && sed -i "s|^tvbox:|${{LINUXBOX_USER}}:|g" /etc/shadow 2>/dev/null || true
        [ -f /etc/group ] && sed -i "s|tvbox|${{LINUXBOX_USER}}|g" /etc/group 2>/dev/null || true
    elif command -v adduser >/dev/null 2>&1; then
        adduser -D -s /bin/sh "$LINUXBOX_USER" 2>/dev/null || true
    fi
fi
if command -v addgroup >/dev/null 2>&1; then
    for grp in wheel video audio input plugdev netdev; do
        addgroup "$LINUXBOX_USER" "$grp" >/dev/null 2>&1 || true
    done
elif command -v usermod >/dev/null 2>&1; then
    usermod -aG video,audio,input,plugdev,netdev "$LINUXBOX_USER" >/dev/null 2>&1 || true
fi

mkdir -p "/home/$LINUXBOX_USER/.config/linuxbox"
for cfgf in accounts.json ytfree.json; do
    if [ -f "/home/$LINUXBOX_USER/.config/btv/$cfgf" ] && [ ! -f "/home/$LINUXBOX_USER/.config/linuxbox/$cfgf" ]; then
        cp -p "/home/$LINUXBOX_USER/.config/btv/$cfgf" "/home/$LINUXBOX_USER/.config/linuxbox/$cfgf" 2>/dev/null || true
    fi
done
[ -d "$STAGE/home/$LINUXBOX_USER" ] && cp -rf "$STAGE/home/$LINUXBOX_USER/." "/home/$LINUXBOX_USER/" 2>/dev/null || true
rm -f "/home/$LINUXBOX_USER/Desktop/"*-nura-*.desktop 2>/dev/null || true
[ -d "$STAGE/root" ] && cp -rf "$STAGE/root/." /root/ 2>/dev/null || true
chmod +x "/home/$LINUXBOX_USER/.xinitrc" /root/.xinitrc 2>/dev/null || true
chmod 600 "/home/$LINUXBOX_USER/.config/linuxbox/accounts.json" 2>/dev/null || true
echo "$LINUXBOX_USER ALL=(ALL) NOPASSWD: ALL" > "/etc/sudoers.d/$LINUXBOX_USER"
chmod 440 "/etc/sudoers.d/$LINUXBOX_USER" 2>/dev/null || true

USER_UID=$(id -u "$LINUXBOX_USER" 2>/dev/null || id -u)
USER_GID=$(id -g "$LINUXBOX_USER" 2>/dev/null || id -g)
rm -f /tmp/linuxbox-kodi-action*.json /tmp/linuxbox-active-qr.json /tmp/linuxbox-account-autofill.json /run/linuxbox_standby_hold 2>/dev/null || true
mkdir -p /tmp/linuxbox-kodi-ipc 2>/dev/null || true
chown "${{USER_UID}}:${{USER_GID}}" /tmp/linuxbox-kodi-ipc 2>/dev/null || true
chmod 755 /tmp/linuxbox-kodi-ipc 2>/dev/null || true
NEED_X_RESTART="$FORCE_X_RESTART"
WM_OWNER=$(ps_all user,args | awk '/(e16|tint2)/ && !/awk/ {{print $1; exit}}')
if [ -n "$WM_OWNER" ] && [ "$WM_OWNER" != "$LINUXBOX_USER" ]; then
    NEED_X_RESTART=1
fi
if [ "$WAS_LINUXTV" -eq 0 ]; then
    TTY1_ROOT=$(ps_all user,tty,args | awk '$1=="root" && ($2=="tty1" || $2=="/dev/tty1") && $3 ~ /(^|\/)(sh|ash|bash)$/ && $0 !~ /btv-autologin|autologin|startx|xinit/ {{print $1; exit}}')
    if [ -n "$TTY1_ROOT" ]; then
        NEED_X_RESTART=1
    fi
    if ! pidof e16 >/dev/null 2>&1 && ! pidof Xorg >/dev/null 2>&1 && [ -x /usr/local/bin/start-desktop ]; then
        NEED_X_RESTART=1
    fi
fi
if [ -f "/home/$LINUXBOX_USER/.Xauthority" ] && [ "$(stat -c '%u' "/home/$LINUXBOX_USER/.Xauthority" 2>/dev/null || echo "$USER_UID")" -ne "$USER_UID" ]; then
    NEED_X_RESTART=1
fi
chown -R "${{USER_UID}}:${{USER_GID}}" "/home/$LINUXBOX_USER" 2>/dev/null || true
[ -d "/home/$LINUXBOX_USER/.ssh" ] && chmod 700 "/home/$LINUXBOX_USER/.ssh" && chmod 600 "/home/$LINUXBOX_USER/.ssh/authorized_keys" 2>/dev/null || true
[ -d "/root/.ssh" ] && chmod 700 "/root/.ssh" && chmod 600 "/root/.ssh/authorized_keys" 2>/dev/null || true

if command -v apk >/dev/null 2>&1; then
    echo ">>> [3/6] Configurando repositorios Alpine + OpenRC..."
    cp -rf "$STAGE/etc/init.d/." /etc/init.d/ 2>/dev/null || true
    for svc in leds-early box-performance ir-remote boot-ready; do
        [ -f "/etc/init.d/$svc" ] && chown root:root "/etc/init.d/$svc" && chmod +x "/etc/init.d/$svc" 2>/dev/null || true
    done
    chmod 755 /etc/init.d 2>/dev/null || true
    [ -f /etc/inittab ] && sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/autologin 38400 tty1 linux|g' /etc/inittab 2>/dev/null || true
    kill -HUP 1 2>/dev/null || true

    rm -f /etc/runlevels/boot/hwclock /etc/runlevels/boot/postmarketos-zram-swap /etc/runlevels/default/postmarketos-zram-swap \
          /etc/runlevels/boot/zram-init /etc/runlevels/default/zram-init /etc/runlevels/default/alsa \
          /etc/runlevels/default/swapfile /etc/runlevels/default/box-performance /etc/runlevels/default/dbus \
          /etc/runlevels/boot/leds-early /etc/runlevels/default/leds-early \
          /etc/runlevels/sysinit/boot-ready /etc/runlevels/boot/boot-ready \
          /etc/runlevels/sysinit/btv-* /etc/runlevels/boot/btv-* /etc/runlevels/default/btv-* \
          /etc/init.d/btv-leds-early /etc/init.d/btv-performance /etc/init.d/btv-ir-remote /etc/init.d/btv-boot-ready \
          /etc/init.d/zram-init /etc/init.d/postmarketos-zram-swap 2>/dev/null || true

    for bloat in sleep-inhibitor haveged mpd shairport-sync mosquitto; do
        case " {svc_default} " in
            *" $bloat "*) ;;
            *)
                [ -x "/etc/init.d/$bloat" ] && rc-service "$bloat" stop >/dev/null 2>&1 || true
                rm -f "/etc/runlevels/default/$bloat" "/etc/runlevels/boot/$bloat" "/etc/runlevels/sysinit/$bloat" 2>/dev/null || true
                ;;
        esac
    done

    mkdir -p /etc/runlevels/sysinit /etc/runlevels/boot /etc/runlevels/default
    for s in {svc_sysinit}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/sysinit/$s" 2>/dev/null || true; done
    for s in {svc_boot}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/boot/$s" 2>/dev/null || true; done
    for s in {svc_default}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/default/$s" 2>/dev/null || true; done
    if ! ls /sys/class/bluetooth/hci* >/dev/null 2>&1; then
        [ -x /etc/init.d/bluetooth ] && rc-service bluetooth stop >/dev/null 2>&1 || true
        rm -f /etc/runlevels/default/bluetooth /etc/runlevels/boot/bluetooth 2>/dev/null || true
    fi
    if [ -f /etc/rc.conf ]; then
        if grep -qE '^#?rc_parallel=' /etc/rc.conf; then
            sed -i -E 's|^#?rc_parallel=.*|rc_parallel="YES"|' /etc/rc.conf 2>/dev/null || true
        else
            printf '\nrc_parallel="YES"\n' >> /etc/rc.conf 2>/dev/null || true
        fi
    fi

    case " {svc_default} " in
        *" networkmanager "*)
            rm -f /etc/runlevels/default/dhcpcd /etc/runlevels/boot/dhcpcd 2>/dev/null || true
            killall -KILL dhcpcd >/dev/null 2>&1 || true
            rm -rf /run/dhcpcd 2>/dev/null || true
            if ip -4 addr show dev eth0 2>/dev/null | grep -qE 'inet (10\.|172\.(1[6-9]|2[0-9]|3[01])\.|192\.168\.)'; then
                for apipa in $(ip -4 addr show dev eth0 2>/dev/null | awk '/inet 169\.254\./ {{print $2}}'); do
                    ip addr del "$apipa" dev eth0 2>/dev/null || true
                done
            fi
            ;;
    esac

    printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf.head 2>/dev/null || true
    if ! grep -qE '^nameserver[[:space:]]+[0-9]+\.' /etc/resolv.conf 2>/dev/null; then
        printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf 2>/dev/null || true
    fi
    if [ -f /etc/apk/repositories ]; then
        sed -i 's|http://cdn.alpinelinux.org|https://dl-cdn.alpinelinux.org|g; s|dl-cdn.alpinelinux.org/edge/|dl-cdn.alpinelinux.org/alpine/edge/|g; s|^/mnt/pmbootstrap/packages|#/mnt/pmbootstrap/packages|g' /etc/apk/repositories 2>/dev/null || true
        grep -q "{branch}/main" /etc/apk/repositories || echo "{mirror}/{branch}/main" >> /etc/apk/repositories
        grep -q "{branch}/community" /etc/apk/repositories || echo "{mirror}/{branch}/community" >> /etc/apk/repositories
    fi

    if [ "$SKIP_PKGS" -eq 1 ]; then
        echo ">>> [4/6] Pacotes ignorados (--skip-packages)"
    else
        echo ">>> [4/6] Instalando pacotes obrigatorios e opcionais..."
        if [ "$(date +%s 2>/dev/null || echo 0)" -lt "$HOST_EPOCH" ]; then
            echo ">>> [clock] Ajustando relogio do aparelho para $HOST_UTC UTC..."
            date -u -s "$HOST_UTC" >/dev/null 2>&1 || true
            command -v chronyc >/dev/null 2>&1 && chronyc makestep >/dev/null 2>&1 || true
        fi
        apk update || true
        apk fix >/dev/null 2>&1 || true
        if [ -n "{alp_req}" ]; then
            if ! apk add {alp_req}; then
                for req in {alp_req}; do
                    apk add "$req" >/dev/null || echo "  [aviso] falha pacote obrigatorio: $req"
                done
            fi
        fi
        if ! command -v sudo >/dev/null 2>&1; then
            apk add sudo >/dev/null 2>&1 || true
        fi
        if [ -n "{alp_opt}" ]; then
            if ! apk add {alp_opt} >/dev/null 2>&1; then
                for opt in {alp_opt}; do
                    apk add "$opt" >/dev/null 2>&1 || echo "  [aviso] pacote opcional indisponivel em $(uname -m 2>/dev/null || echo target): $opt"
                done
            fi
        fi
        rm -rf /var/cache/apk/* 2>/dev/null || true
    fi
    PWM_SRC="/usr/local/src/linuxbox/linuxbox-led-pwm.c"
    PWM_BIN="/usr/local/lib/linuxbox-led-pwm"
    PWM_SHA="/usr/local/lib/linuxbox-led-pwm.sha256"
    if [ -f "$PWM_SRC" ]; then
        SRC_SHA=$(sha256sum "$PWM_SRC" 2>/dev/null | cut -d' ' -f1)
        SAVED_SHA=$(cat "$PWM_SHA" 2>/dev/null || true)
        if [ ! -x "$PWM_BIN" ] || [ -z "$SRC_SHA" ] || [ "$SRC_SHA" != "$SAVED_SHA" ]; then
            echo ">>> [C/PWM] Compilando helper nativo /usr/local/lib/linuxbox-led-pwm..."
            if [ "$(date +%s 2>/dev/null || echo 0)" -lt "$HOST_EPOCH" ]; then
                date -u -s "$HOST_UTC" >/dev/null 2>&1 || true
            fi
            ADDED_PWM_VIRT=0
            if ! command -v gcc >/dev/null 2>&1; then
                apk add --no-cache --virtual .lb-c-build gcc musl-dev linux-headers >/dev/null 2>&1 && ADDED_PWM_VIRT=1 || true
            fi
            if command -v gcc >/dev/null 2>&1 && gcc -O2 -Wall -pthread "$PWM_SRC" -o "${{PWM_BIN}}.new" 2>/dev/null; then
                chmod 755 "${{PWM_BIN}}.new" 2>/dev/null || true
                chown root:root "${{PWM_BIN}}.new" 2>/dev/null || true
                mv -f "${{PWM_BIN}}.new" "$PWM_BIN"
                [ -n "$SRC_SHA" ] && printf '%s\n' "$SRC_SHA" > "$PWM_SHA" 2>/dev/null || true
                echo ">>> [C/PWM] Helper nativo compilado e instalado."
            else
                rm -f "${{PWM_BIN}}.new" 2>/dev/null || true
                echo "  [aviso] compilacao C do helper PWM falhou; mantendo fallback Python."
            fi
            if [ "$ADDED_PWM_VIRT" -eq 1 ]; then
                apk del .lb-c-build >/dev/null 2>&1 || true
            fi
            rm -rf /var/cache/apk/* 2>/dev/null || true
        fi
    fi
    for s in {svc_sysinit}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/sysinit/$s" 2>/dev/null || true; done
    for s in {svc_boot}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/boot/$s" 2>/dev/null || true; done
    for s in {svc_default}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/default/$s" 2>/dev/null || true; done
    find /etc/init.d /etc/runlevels /etc/conf.d -exec touch -h -d "2025-01-01 00:00:00" {{}} + 2>/dev/null || \
        find /etc/init.d /etc/runlevels /etc/conf.d -exec touch -d "2025-01-01 00:00:00" {{}} + 2>/dev/null || true
    rm -f /var/cache/rc/deptree /var/cache/rc/depconfig /run/openrc/deptree /run/openrc/depconfig 2>/dev/null || true
    /sbin/rc-update -u >/dev/null 2>&1 || /usr/libexec/rc/bin/rc-depend -u >/dev/null 2>&1 || true
    mkdir -p /var/cache/rc 2>/dev/null || true
    [ -f /run/openrc/deptree ] && cp -f /run/openrc/deptree /var/cache/rc/deptree 2>/dev/null || true
    [ -f /run/openrc/depconfig ] && cp -f /run/openrc/depconfig /var/cache/rc/depconfig 2>/dev/null || true
    touch -d "2025-01-01 00:00:01" /run/openrc/deptree /run/openrc/depconfig /var/cache/rc/deptree /var/cache/rc/depconfig 2>/dev/null || true
elif command -v apt-get >/dev/null 2>&1; then
    if [ "$SKIP_PKGS" -eq 1 ]; then
        echo ">>> [4/6] Pacotes Debian ignorados (--skip-packages)"
    else
        echo ">>> [3/6] Instalando pacotes Debian/Armbian..."
        apt-get update || true
        if [ -n "{deb_req}" ]; then
            DEBIAN_FRONTEND=noninteractive apt-get install -y {deb_req} || true
        fi
        for opt in {deb_opt}; do
            DEBIAN_FRONTEND=noninteractive apt-get install -y "$opt" >/dev/null 2>&1 || echo "  [aviso] opcional indisponivel: $opt"
        done
    fi
fi

if [ -x /bin/bash ]; then
    sed -i "s|^\(${{LINUXBOX_USER}}:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*|\1/bin/bash|" /etc/passwd 2>/dev/null || true
    if [ ! -f "/home/$LINUXBOX_USER/.bashrc" ]; then
        cat << 'EOF_BASHRC' > "/home/$LINUXBOX_USER/.bashrc"
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PS1='\u@\h:\w\$ '
[ -f /usr/share/bash-completion/bash_completion ] && . /usr/share/bash-completion/bash_completion
EOF_BASHRC
        chown "${{USER_UID}}:${{USER_GID}}" "/home/$LINUXBOX_USER/.bashrc" 2>/dev/null || true
    fi
fi

echo ">>> [5/6] Aplicando HDMI, sysctl, tema e servicos..."
sysctl -p /etc/sysctl.conf >/dev/null 2>&1 || true
/usr/local/bin/hdmi-init --force 2>/dev/null || true
if [ -r /sys/block/zram0/disksize ] && grep -q "/dev/zram0" /proc/swaps 2>/dev/null; then
    TARGET_ZRAM_MB=""
    [ -f /etc/linuxbox/runtime.env ] && TARGET_ZRAM_MB=$(awk -F= '$1=="LINUXBOX_ZRAM_SIZE_MB"{{gsub(/"/,"",$2); print $2; exit}}' /etc/linuxbox/runtime.env 2>/dev/null || true)
    TARGET_ZRAM_BYTES=$(( ${{TARGET_ZRAM_MB:-512}} * 1024 * 1024 ))
    CUR_ZRAM_BYTES=$(cat /sys/block/zram0/disksize 2>/dev/null || echo 0)
    if [ "${{CUR_ZRAM_BYTES:-0}}" -ne "$TARGET_ZRAM_BYTES" ]; then
        MEM_AVAIL_KB=$(awk '/^MemAvailable:/{{print $2; exit}}' /proc/meminfo 2>/dev/null || echo 0)
        SWAP_USED_KB=$(awk '($1=="/dev/zram0"){{print $4; exit}}' /proc/swaps 2>/dev/null || echo 0)
        if [ "${{MEM_AVAIL_KB:-0}}" -gt $(( ${{SWAP_USED_KB:-0}} + 131072 )) ]; then
            swapoff /dev/zram0 2>/dev/null || true
        fi
    fi
fi
if [ -x /etc/init.d/box-performance ]; then
    /etc/init.d/box-performance restart 2>/dev/null || true
fi
if [ -x /etc/init.d/ir-remote ]; then
    /etc/init.d/ir-remote restart 2>/dev/null || true
fi
if [ -x /etc/init.d/elogind ]; then
    rc-service elogind reload >/dev/null 2>&1 || true
fi
if [ -x /etc/init.d/chronyd ]; then
    rc-service chronyd restart >/dev/null 2>&1 || rc-service chronyd start >/dev/null 2>&1 || true
fi
if [ -x /etc/init.d/nftables ] && command -v nft >/dev/null 2>&1; then
    if nft -c -f /etc/nftables.nft >/dev/null 2>&1; then
        rc-service nftables reload >/dev/null 2>&1 || true
    fi
fi
if command -v nmcli >/dev/null 2>&1 && pidof NetworkManager >/dev/null 2>&1; then
    nmcli general reload conf >/dev/null 2>&1 || true
    nmcli connection reload >/dev/null 2>&1 || true
fi
killall -HUP dbus-daemon 2>/dev/null || true
if [ "$WAS_LINUXTV" -eq 1 ] && ! pgrep -x Xorg >/dev/null 2>&1; then
    pkill -u "$LINUXBOX_USER" -f 'at-spi-bus-launcher|at-spi2/accessibility\.conf|gnome-keyring-daemon|dbus-daemon.*--session' 2>/dev/null || true
fi
for s in {svc_default}; do
    case "$s" in
        sshd|networkmanager|bluetooth|ir-remote|chronyd) continue ;;
    esac
    if [ "$s" = "boot-ready" ] && [ -x "/etc/init.d/$s" ]; then
        /etc/init.d/boot-ready restart >/dev/null 2>&1 || true
    elif [ -x "/etc/init.d/$s" ] && ! rc-service "$s" status >/dev/null 2>&1; then
        rc-service "$s" start >/dev/null 2>&1 || true
    fi
done

if [ "$NEED_X_RESTART" -eq 1 ]; then
    echo ">>> Reiniciando sessao PCBox (X11) para usuario '$LINUXBOX_USER' (UID $USER_UID)..."
    mkdir -p /run && printf 'pcbox\n' > /run/linuxbox-session-mode 2>/dev/null || true
    if pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1; then
        pkill -TERM -x kodi-gbm 2>/dev/null || true
        pkill -TERM -x kodi.bin 2>/dev/null || true
        sleep 2
        pkill -KILL -x kodi-gbm 2>/dev/null || true
        pkill -KILL -x kodi.bin 2>/dev/null || true
    fi
    killall -TERM e16 tint2 pcmanfm Xorg X theme-switcher eesh 2>/dev/null || true
    sleep 1
    rm -f "/home/$LINUXBOX_USER/.Xauthority" /home/"$LINUXBOX_USER"/.serverauth.* /tmp/.X0-lock /tmp/.X11-unix/X0 2>/dev/null || true
    TTY1_PIDS=$(ps_all pid,tty | awk '($2=="tty1" || $2=="/dev/tty1") {{print $1}}')
    if [ -z "$TTY1_PIDS" ]; then
        TTY1_PIDS=$(ps_all pid,args | awk '/tty1/ && !/awk/ {{print $1}}')
    fi
    if [ -n "$TTY1_PIDS" ]; then
        kill -HUP $TTY1_PIDS 2>/dev/null || true
        sleep 1
        kill -KILL $TTY1_PIDS 2>/dev/null || true
    fi
    mkdir -p /run && printf 'pcbox\n' > /run/linuxbox-session-mode 2>/dev/null || true
    kill -HUP 1 2>/dev/null || true
elif [ "$WAS_LINUXTV" -eq 0 ] && (pidof Xorg >/dev/null 2>&1 || pidof X >/dev/null 2>&1); then
    export DISPLAY=:0
    E16_PID=$(pidof e16 2>/dev/null | awk '{{print $1}}')
    DBUS_ADDR=""
    if [ -n "$E16_PID" ] && [ -r "/proc/$E16_PID/environ" ]; then
        DBUS_ADDR=$(tr '\0' '\n' < "/proc/$E16_PID/environ" 2>/dev/null | awk -F= '$1=="DBUS_SESSION_BUS_ADDRESS"{{sub(/^[^=]*=/,""); print; exit}}')
    fi
    if [ -z "$DBUS_ADDR" ]; then
        DBUS_PID=$(ps_all pid,user,args | awk -v u="$LINUXBOX_USER" '$2==u && /dbus-daemon.*--session/ && !/awk/{{print $1; exit}}')
        if [ -n "$DBUS_PID" ] && [ -r "/proc/$DBUS_PID/environ" ]; then
            DBUS_ADDR=$(tr '\0' '\n' < "/proc/$DBUS_PID/environ" 2>/dev/null | awk -F= '$1=="DBUS_SESSION_BUS_ADDRESS"{{sub(/^[^=]*=/,""); print; exit}}')
        fi
    fi
    XRT="/tmp/linuxbox-runtime-$USER_UID"
    mkdir -p "$XRT" "/home/$LINUXBOX_USER/Desktop" "/home/$LINUXBOX_USER/.config" 2>/dev/null || true
    chown "${{USER_UID}}:${{USER_GID}}" "$XRT" "/home/$LINUXBOX_USER/Desktop" "/home/$LINUXBOX_USER/.config" 2>/dev/null || true
    chmod 700 "$XRT" 2>/dev/null || true
    if [ ! -s "/home/$LINUXBOX_USER/.config/user-dirs.dirs" ]; then
        printf 'XDG_DESKTOP_DIR="$HOME/Desktop"\n' > "/home/$LINUXBOX_USER/.config/user-dirs.dirs" 2>/dev/null || true
        chown "${{USER_UID}}:${{USER_GID}}" "/home/$LINUXBOX_USER/.config/user-dirs.dirs" 2>/dev/null || true
    fi
    if command -v su-exec >/dev/null 2>&1; then
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" /usr/local/bin/theme-switcher >/dev/null 2>&1 || true
        if [ -s /usr/share/backgrounds/nura_cyber_hd.ppm ] && command -v feh >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" su-exec "$LINUXBOX_USER" feh --bg-scale /usr/share/backgrounds/nura_cyber_hd.ppm >/dev/null 2>&1 || true
        fi
        killall pcmanfm tint2 volumeicon nm-applet blueman-applet 2>/dev/null || true
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup pcmanfm --desktop --profile default </dev/null >/tmp/linuxbox-pcmanfm.log 2>&1 &
        XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup tint2 </dev/null >/dev/null 2>&1 &
        sleep 1
        if command -v volumeicon >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup volumeicon </dev/null >/tmp/linuxbox-volumeicon.log 2>&1 &
        fi
        if command -v nm-applet >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup nm-applet </dev/null >/tmp/linuxbox-nm-applet.log 2>&1 &
        fi
        if command -v blueman-applet >/dev/null 2>&1 && ls /sys/class/bluetooth/hci* >/dev/null 2>&1; then
            XAUTHORITY="/home/$LINUXBOX_USER/.Xauthority" XDG_RUNTIME_DIR="$XRT" DBUS_SESSION_BUS_ADDRESS="$DBUS_ADDR" su-exec "$LINUXBOX_USER" nohup blueman-applet </dev/null >/tmp/linuxbox-blueman-applet.log 2>&1 &
        fi
    fi
fi

if [ "$WAS_LINUXTV" -eq 1 ] && [ "$NEED_X_RESTART" -eq 0 ]; then
    echo ">>> Recarregando LinuxTV GBM (parando Kodi antes do bootstrap para preservar guisettings/skin.linuxbox)..."
    if pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1; then
        pkill -TERM -x kodi-gbm 2>/dev/null || true
        pkill -TERM -x kodi.bin 2>/dev/null || true
        i=0
        while [ "$i" -lt 10 ]; do
            pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1 || break
            sleep 0.5
            i=$((i + 1))
        done
        pkill -KILL -x kodi-gbm 2>/dev/null || true
        pkill -KILL -x kodi.bin 2>/dev/null || true
    fi
fi

if [ -x /usr/local/bin/linuxtv-init ] && command -v python3 >/dev/null 2>&1; then
    if [ "$HAS_LINUXTV" -eq 1 ]; then
        /usr/bin/python3 /usr/local/bin/linuxtv-init --sync-extlinux --cma-mb "$LINUXBOX_CMA_MB" --include-linuxtv || true
    else
        /usr/bin/python3 /usr/local/bin/linuxtv-init --sync-extlinux --cma-mb "$LINUXBOX_CMA_MB" || true
    fi
fi

if [ "$HAS_LINUXTV" -eq 1 ]; then
    if [ -d /usr/lib/kodi/addons ] && [ ! -e /usr/bin/addons ]; then
        ln -sfn /usr/lib/kodi/addons /usr/bin/addons 2>/dev/null || true
    fi
    if [ "$SKIP_PKGS" -eq 0 ] && [ -x /usr/local/bin/linuxtv-setup ] && command -v python3 >/dev/null 2>&1; then
        /usr/bin/python3 /usr/local/bin/linuxtv-setup --ensure-only --home "/home/$LINUXBOX_USER" || echo "  [aviso] linuxtv-setup --ensure-only falhou (verifique rede/Widevine)"
    elif [ -x /usr/local/bin/linuxtv-init ] && command -v python3 >/dev/null 2>&1; then
        /usr/bin/python3 /usr/local/bin/linuxtv-init --home "/home/$LINUXBOX_USER" >/dev/null 2>&1 || true
    fi
    if [ "$WAS_LINUXTV" -eq 1 ] && [ "$NEED_X_RESTART" -eq 0 ] && [ -x /usr/local/bin/mode-switch ]; then
        /usr/local/bin/mode-switch linuxtv >/dev/null 2>&1 || true
        j=0
        while [ "$j" -lt 20 ]; do
            (pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1) && break
            sleep 1
            j=$((j + 1))
        done
        if command -v python3 >/dev/null 2>&1; then
            k=0
            while [ "$k" -lt 12 ]; do
                if python3 -c "import urllib.request; r = urllib.request.Request('http://{kodi_host}:{kodi_port}/jsonrpc', data=b'{{\"jsonrpc\":\"2.0\",\"method\":\"JSONRPC.Ping\",\"id\":1}}', headers={{'Content-Type':'application/json'}}); urllib.request.urlopen(r, timeout=1.5).read()" >/dev/null 2>&1; then
                    break
                fi
                sleep 1
                k=$((k + 1))
            done
        else
            sleep 3
        fi
    fi
fi

echo ">>> [6/6] Finalizando..."
command -v fstrim >/dev/null 2>&1 && fstrim / >/dev/null 2>&1 || true
sync
echo "[OTA_COMMIT_SUCCESS] host=$LINUXBOX_HOST user=$LINUXBOX_USER"
"#
    )
}

fn append_dir_to_tar<W: std::io::Write>(
    builder: &mut Builder<W>,
    tar_path: &str,
    mode: u32,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_size(0);
    header.set_mode(mode);
    header.set_mtime(1_735_689_600);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    builder.append_data(&mut header, tar_path, std::io::empty())?;
    Ok(())
}

fn append_bytes_to_tar<W: std::io::Write>(
    builder: &mut Builder<W>,
    tar_path: &str,
    data: &[u8],
    mode: u32,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_mtime(1_735_689_600); // 2025-01-01 deterministico (anti clock-skew)
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    builder.append_data(&mut header, tar_path, data)?;
    Ok(())
}

static OTA_STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn build_ota_tar_gz_with_manifest(
    ctx: &AppContext,
    opts: &OtaOptions,
) -> Result<(Vec<u8>, OtaManifest)> {
    let seq = OTA_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_stage =
        std::env::temp_dir().join(format!("linuxbox_ota_stage_{}_{}", std::process::id(), seq));
    render_to_dir(ctx, &tmp_stage)?;

    let rootfs = tmp_stage.join("rootfs");
    let manifest = compute_stage_manifest(ctx, &rootfs)?;
    let manifest_json = serde_json::to_string_pretty(&manifest)? + "\n";
    fs::create_dir_all(rootfs.join("etc/linuxbox"))?;
    fs::write(rootfs.join("etc/linuxbox/manifest.json"), manifest_json.as_bytes())?;

    let apply_sh = build_apply_ota_script(ctx, opts).replace("\r\n", "\n");
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut tar = Builder::new(encoder);

    append_bytes_to_tar(&mut tar, "apply_ota.sh", apply_sh.as_bytes(), 0o755)?;

    for entry in WalkDir::new(&rootfs).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        let rel = entry.path().strip_prefix(&tmp_stage)?;
        let rel_unix = rel.to_string_lossy().replace('\\', "/");
        if entry.file_type().is_dir() {
            let mode = if rel_unix.ends_with("/.ssh") { 0o700 } else { 0o755 };
            append_dir_to_tar(&mut tar, &rel_unix, mode)?;
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let data = fs::read(entry.path())
            .with_context(|| format!("Reading staged file '{}'", entry.path().display()))?;

        let mode = if rel_unix.starts_with("rootfs/usr/local/bin/")
            || rel_unix.starts_with("rootfs/etc/init.d/")
            || rel_unix.ends_with("/.xinitrc")
        {
            0o755
        } else if rel_unix.ends_with("/authorized_keys") || rel_unix.ends_with(".nmconnection") {
            0o600
        } else {
            0o644
        };
        append_bytes_to_tar(&mut tar, &rel_unix, &data, mode)?;
    }

    let gz = tar.into_inner()?;
    let bytes = gz.finish()?;
    let _ = fs::remove_dir_all(&tmp_stage);
    Ok((bytes, manifest))
}

pub fn build_ota_tar_gz(ctx: &AppContext) -> Result<Vec<u8>> {
    let (bytes, _) = build_ota_tar_gz_with_manifest(ctx, &OtaOptions::default())?;
    Ok(bytes)
}

pub fn fetch_remote_manifest(host: &str, cfg: &linuxbox_schema::DeviceConfig) -> Option<OtaManifest> {
    let out = run_ssh_command(
        host,
        cfg,
        "if [ -f /etc/linuxbox/manifest.json ]; then cat /etc/linuxbox/manifest.json; elif [ -f /etc/btv/manifest.json ]; then cat /etc/btv/manifest.json; fi 2>/dev/null || true",
    )
    .ok()?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

pub fn create_remote_snapshot(
    host: &str,
    cfg: &linuxbox_schema::DeviceConfig,
) -> Result<Option<String>> {
    let snap_sh = format!(
        r#"mkdir -p /var/backups/linuxbox
BACKUP_PATH="/var/backups/linuxbox/pre_$(date -u +%Y%m%d_%H%M%S 2>/dev/null || echo 0).tar.gz"
ITEMS=""
for p in {BACKUP_SNAPSHOT_ITEMS}; do
    [ -e "/$p" ] && ITEMS="$ITEMS $p"
done
if [ -n "$ITEMS" ]; then
    tar -czf "$BACKUP_PATH" -C / $ITEMS 2>/dev/null || exit 1
    echo "[OTA_BACKUP_PATH] $BACKUP_PATH"
fi
BCOUNT=0
for bf in $(ls -1t /var/backups/linuxbox/pre_*.tar.gz 2>/dev/null); do
    BCOUNT=$((BCOUNT + 1))
    [ "$BCOUNT" -gt 3 ] && rm -f "$bf" 2>/dev/null || true
done"#
    );
    let cmd = if cfg.user == "root" {
        snap_sh.to_string()
    } else {
        let pw = cfg.ssh_password.replace('\'', "'\\''");
        format!("printf '%s\\n' '{pw}' | sudo -S sh -c '{}'", snap_sh.replace('\'', "'\\''"))
    };
    let out = run_ssh_command(host, cfg, &cmd)?;
    if !out.status.success() {
        bail!(
            "Failed to create remote backup snapshot on {host}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("[OTA_BACKUP_PATH] "))
        .map(|s| s.trim().to_string());
    Ok(path)
}

pub fn rollback_remote_backup(
    host: &str,
    cfg: &linuxbox_schema::DeviceConfig,
    backup_path: &str,
) -> Result<()> {
    let trimmed = backup_path.trim();
    if (!trimmed.starts_with("/var/backups/linuxbox/pre_")
        && !trimmed.starts_with("/var/backups/btv/pre_"))
        || !trimmed.ends_with(".tar.gz")
        || trimmed.contains("..")
        || trimmed.contains('\'')
    {
        bail!("Refusing invalid backup path for rollback: '{trimmed}'");
    }
    let inner = format!(
        "tar -xzf '{trimmed}' -C / && sysctl -p /etc/sysctl.conf >/dev/null 2>&1 || true; [ -x /etc/init.d/box-performance ] && /etc/init.d/box-performance restart >/dev/null 2>&1 || true; [ -x /etc/init.d/ir-remote ] && /etc/init.d/ir-remote restart >/dev/null 2>&1 || true; sync"
    );
    let cmd = if cfg.user == "root" {
        inner
    } else {
        let pw = cfg.ssh_password.replace('\'', "'\\''");
        format!("printf '%s\\n' '{pw}' | sudo -S sh -c '{}'", inner.replace('\'', "'\\''"))
    };
    let out = run_ssh_command(host, cfg, &cmd)?;
    if !out.status.success() {
        bail!("Rollback failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

pub fn run_ota_with_options(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    dry_run: bool,
    out_opt: Option<&Path>,
    opts: &OtaOptions,
    quiet: bool,
) -> Result<OtaRunResult> {
    if !dry_run && std::env::var_os("LINUXBOX_SKIP_DAEMON_BUILD").is_none() {
        match crate::daemon_build::build_daemon_for_arch(&ctx.root, &ctx.board.arch) {
            Ok(bin_path) => {
                if !quiet {
                    let bytes = fs::metadata(&bin_path).map(|m| m.len()).unwrap_or(0);
                    println!(
                        "native linuxbox-daemon ({}) ready: {} bytes",
                        ctx.board.arch, bytes
                    );
                }
            }
            Err(err) => {
                if !quiet {
                    eprintln!(
                        "[warn] native linuxbox-daemon build skipped ({err}); falling back to Python daemons"
                    );
                }
            }
        }
    }
    let (payload, manifest) = build_ota_tar_gz_with_manifest(ctx, opts)?;
    if dry_run {
        let out_path = out_opt
            .map(PathBuf::from)
            .unwrap_or_else(|| ctx.root.join(".linuxbox").join("ota-dry-run.tar.gz"));
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&out_path, &payload)?;
        if !quiet {
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliOtaDryRun,
                    &[
                        ("bytes", &payload.len().to_string()),
                        ("manifest", &manifest.manifest_sha256[..12]),
                        ("path", &out_path.display().to_string()),
                    ],
                )
            );
        }
        return Ok(OtaRunResult {
            host: String::new(),
            backup_path: None,
            stdout: String::new(),
        });
    }

    let target_ip = match host_opt {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            if let (Some(found), _) = discover_box_with_options(ctx, None, quiet)? {
                found
            } else {
                resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
            }
        }
    };

    if !quiet {
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliOtaSending,
                &[
                    ("bytes", &payload.len().to_string()),
                    ("user", &ctx.config.device.user),
                    ("host", &target_ip),
                ],
            )
        );
    }

    let remote_exec = if ctx.config.device.user == "root" {
        "cat > /tmp/linuxbox_ota_payload.tar.gz && rm -rf /tmp/linuxbox_ota && mkdir -p /tmp/linuxbox_ota && tar -xzf /tmp/linuxbox_ota_payload.tar.gz -C /tmp/linuxbox_ota && rm -f /tmp/linuxbox_ota_payload.tar.gz && sh /tmp/linuxbox_ota/apply_ota.sh".to_string()
    } else {
        let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");
        format!(
            "cat > /tmp/linuxbox_ota_payload.tar.gz && printf '%s\\n' '{pw}' | sudo -S sh -c 'rm -rf /tmp/linuxbox_ota && mkdir -p /tmp/linuxbox_ota && tar -xzf /tmp/linuxbox_ota_payload.tar.gz -C /tmp/linuxbox_ota && rm -f /tmp/linuxbox_ota_payload.tar.gz && sh /tmp/linuxbox_ota/apply_ota.sh'"
        )
    };

    let output = stream_bytes_ssh(&target_ip, &ctx.config.device, &payload, &remote_exec)?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !quiet {
        println!("{stdout}");
        if !stderr.trim().is_empty() {
            eprintln!("{stderr}");
        }
    }

    if !stdout.contains("OTA_COMMIT_SUCCESS") {
        bail!("OTA did not reach [OTA_COMMIT_SUCCESS] (exit status: {})", output.status);
    }

    let backup_path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("[OTA_BACKUP_PATH] "))
        .map(|s| s.trim().to_string());

    ctx.state.last_discovered_ip = target_ip.clone();
    ctx.state.last_ota_at = Utc::now().to_rfc3339();
    ctx.state.last_board = ctx.board.id.clone();
    ctx.state.last_manifest_sha256 = manifest.manifest_sha256;
    ctx.save_state()?;
    if !quiet {
        println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliOtaConfirmed));
    }
    Ok(OtaRunResult {
        host: target_ip,
        backup_path,
        stdout,
    })
}

pub fn run_ota(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    dry_run: bool,
    out_opt: Option<&Path>,
) -> Result<()> {
    let _ = run_ota_with_options(ctx, host_opt, dry_run, out_opt, &OtaOptions::default(), false)?;
    Ok(())
}
