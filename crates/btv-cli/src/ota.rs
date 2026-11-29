use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use chrono::Utc;
use flate2::write::GzEncoder;
use flate2::Compression;
use tar::{Builder, Header};
use walkdir::WalkDir;

use crate::context::AppContext;
use crate::discover::discover_box;
use crate::ssh::{resolve_ssh_target, stream_bytes_ssh};
use crate::stage::render_to_dir;

fn build_apply_ota_script(ctx: &AppContext) -> String {
    let user = &ctx.config.device.user;
    let hostname = &ctx.config.device.hostname;
    let alp_req = ctx.plan.packages.alpine_required.join(" ");
    let alp_opt = ctx.plan.packages.alpine_optional.join(" ");
    let deb_req = ctx.plan.packages.debian_required.join(" ");
    let deb_opt = ctx.plan.packages.debian_optional.join(" ");
    let svc_sysinit = ctx.plan.openrc.sysinit.join(" ");
    let svc_boot = ctx.plan.openrc.boot.join(" ");
    let svc_default = ctx.plan.openrc.default.join(" ");
    let mirror = &ctx.sources.alpine.mirror;
    let branch = &ctx.sources.alpine.branch;
    let host_epoch = Utc::now().timestamp();
    let host_utc = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();

    format!(
        r#"#!/bin/sh
set -u
umask 022
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
STAGE="/tmp/btv_ota/rootfs"
BTV_USER="{user}"
BTV_HOST="{hostname}"
HOST_EPOCH="{host_epoch}"
HOST_UTC="{host_utc}"

ps_all() {{
    ps -eo "$@" 2>/dev/null || ps -o "$@" 2>/dev/null
}}

for g in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    [ -f "$g" ] && echo "performance" > "$g" 2>/dev/null || true
done

mount -o remount,rw / 2>/dev/null || true
rmmod ssv6051 2>/dev/null || modprobe -r ssv6051 2>/dev/null || true
start-stop-daemon --stop --pidfile /run/btv-led-ctl.pid 2>/dev/null || true
start-stop-daemon --stop --pidfile /run/btv-web-hub.pid 2>/dev/null || true

echo ">>> [1/6] Instalando binarios e scripts em /usr/local/bin..."
mkdir -p /usr/local/bin /etc/btv /etc/init.d /etc/conf.d /etc/X11/xorg.conf.d /etc/firefox/policies /etc/rc_keymaps /etc/modprobe.d /etc/modules-load.d /etc/udev/rules.d /etc/NetworkManager/conf.d /etc/sudoers.d
cp -rf "$STAGE/usr/local/bin/." /usr/local/bin/ 2>/dev/null || true
chmod 755 /usr/local/bin/btv-* 2>/dev/null || true

if [ -x /usr/local/bin/btv-expand-rootfs ]; then
    /usr/bin/python3 /usr/local/bin/btv-expand-rootfs 2>/dev/null || true
fi

echo ">>> [2/6] Aplicando configuracoes SSOT (runtime.env, leds.conf, X11, Firefox policies, desktop)..."
echo "$BTV_HOST" > /etc/hostname
hostname "$BTV_HOST" 2>/dev/null || true
cp -rf "$STAGE/etc/btv/." /etc/btv/ 2>/dev/null || true
cp -rf "$STAGE/etc/firefox/." /etc/firefox/ 2>/dev/null || true
cp -rf "$STAGE/etc/X11/." /etc/X11/ 2>/dev/null || true
cp -rf "$STAGE/etc/rc_keymaps/." /etc/rc_keymaps/ 2>/dev/null || true
cp -rf "$STAGE/etc/modprobe.d/." /etc/modprobe.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/modules-load.d/." /etc/modules-load.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/udev/." /etc/udev/ 2>/dev/null || true
cp -rf "$STAGE/etc/NetworkManager/." /etc/NetworkManager/ 2>/dev/null || true
cp -rf "$STAGE/etc/conf.d/." /etc/conf.d/ 2>/dev/null || true
cp -rf "$STAGE/etc/sysctl.conf" /etc/sysctl.conf 2>/dev/null || true
[ -d "$STAGE/usr/share/pixmaps" ] && cp -rf "$STAGE/usr/share/pixmaps/." /usr/share/pixmaps/ 2>/dev/null || true
[ -d "$STAGE/usr/share/applications" ] && cp -rf "$STAGE/usr/share/applications/." /usr/share/applications/ 2>/dev/null || true
chmod 755 /etc/X11 /etc/X11/xorg.conf.d /etc/btv /etc/firefox /etc/firefox/policies \
          /etc/init.d /etc/udev /etc/udev/rules.d /etc/rc_keymaps /etc/modprobe.d \
          /etc/modules-load.d /etc/NetworkManager /etc/conf.d \
          /usr/local/bin /usr/share/pixmaps /usr/share/applications 2>/dev/null || true

if ! grep -q "^$BTV_USER:" /etc/passwd 2>/dev/null; then
    if grep -q "^tvbox:" /etc/passwd 2>/dev/null; then
        sed -i "s|^tvbox:|${{BTV_USER}}:|g; s|/home/tvbox|/home/${{BTV_USER}}|g" /etc/passwd 2>/dev/null || true
        [ -f /etc/shadow ] && sed -i "s|^tvbox:|${{BTV_USER}}:|g" /etc/shadow 2>/dev/null || true
        [ -f /etc/group ] && sed -i "s|tvbox|${{BTV_USER}}|g" /etc/group 2>/dev/null || true
    elif command -v adduser >/dev/null 2>&1; then
        adduser -D -s /bin/sh "$BTV_USER" 2>/dev/null || true
    fi
fi

mkdir -p "/home/$BTV_USER"
[ -d "$STAGE/home/$BTV_USER" ] && cp -rf "$STAGE/home/$BTV_USER/." "/home/$BTV_USER/" 2>/dev/null || true
[ -d "$STAGE/root" ] && cp -rf "$STAGE/root/." /root/ 2>/dev/null || true
chmod +x "/home/$BTV_USER/.xinitrc" /root/.xinitrc 2>/dev/null || true
echo "$BTV_USER ALL=(ALL) NOPASSWD: ALL" > "/etc/sudoers.d/$BTV_USER"
chmod 440 "/etc/sudoers.d/$BTV_USER" 2>/dev/null || true

USER_UID=$(id -u "$BTV_USER" 2>/dev/null || echo 1000)
USER_GID=$(id -g "$BTV_USER" 2>/dev/null || echo 1000)
NEED_X_RESTART=0
WM_OWNER=$(ps_all user,args | awk '/(e16|tint2)/ && !/awk/ {{print $1; exit}}')
if [ -n "$WM_OWNER" ] && [ "$WM_OWNER" != "$BTV_USER" ]; then
    NEED_X_RESTART=1
fi
TTY1_ROOT=$(ps_all user,tty,args | awk '$1=="root" && ($2=="tty1" || $2=="/dev/tty1") && $3 !~ /getty/ {{print $1; exit}}')
if [ -n "$TTY1_ROOT" ]; then
    NEED_X_RESTART=1
fi
if ! pidof e16 >/dev/null 2>&1 && ! pidof Xorg >/dev/null 2>&1 && [ -x /usr/local/bin/btv-start-desktop ]; then
    NEED_X_RESTART=1
fi
if [ -f "/home/$BTV_USER/.Xauthority" ] && [ "$(stat -c '%u' "/home/$BTV_USER/.Xauthority" 2>/dev/null || echo "$USER_UID")" -ne "$USER_UID" ]; then
    NEED_X_RESTART=1
fi
chown -R "${{USER_UID}}:${{USER_GID}}" "/home/$BTV_USER" 2>/dev/null || true
[ -d "/home/$BTV_USER/.ssh" ] && chmod 700 "/home/$BTV_USER/.ssh" && chmod 600 "/home/$BTV_USER/.ssh/authorized_keys" 2>/dev/null || true
[ -d "/root/.ssh" ] && chmod 700 "/root/.ssh" && chmod 600 "/root/.ssh/authorized_keys" 2>/dev/null || true

if command -v apk >/dev/null 2>&1; then
    echo ">>> [3/6] Configurando repositorios Alpine + OpenRC..."
    cp -rf "$STAGE/etc/init.d/." /etc/init.d/ 2>/dev/null || true
    chmod 755 /etc/init.d 2>/dev/null || true
    chmod +x /etc/init.d/btv-* 2>/dev/null || true
    [ -f /etc/inittab ] && sed -i 's|^tty1::respawn:.*|tty1::respawn:/sbin/getty -n -l /usr/local/bin/btv-autologin 38400 tty1 linux|g' /etc/inittab 2>/dev/null || true

    rm -f /etc/runlevels/boot/hwclock /etc/runlevels/boot/postmarketos-zram-swap /etc/runlevels/default/postmarketos-zram-swap \
          /etc/runlevels/boot/zram-init /etc/runlevels/default/zram-init /etc/runlevels/default/alsa \
          /etc/runlevels/default/swapfile /etc/runlevels/default/btv-performance /etc/runlevels/default/dbus \
          /etc/init.d/zram-init /etc/init.d/postmarketos-zram-swap 2>/dev/null || true

    mkdir -p /etc/runlevels/sysinit /etc/runlevels/boot /etc/runlevels/default
    for s in {svc_sysinit}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/sysinit/$s" 2>/dev/null || true; done
    for s in {svc_boot}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/boot/$s" 2>/dev/null || true; done
    for s in {svc_default}; do [ -f "/etc/init.d/$s" ] && ln -sf "/etc/init.d/$s" "/etc/runlevels/default/$s" 2>/dev/null || true; done

    printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf.head 2>/dev/null || true
    if ! grep -qE '^nameserver[[:space:]]+[0-9]+\.' /etc/resolv.conf 2>/dev/null; then
        printf "nameserver 1.1.1.1\nnameserver 8.8.8.8\n" > /etc/resolv.conf 2>/dev/null || true
    fi
    if [ -f /etc/apk/repositories ]; then
        sed -i 's|http://cdn.alpinelinux.org|https://dl-cdn.alpinelinux.org|g; s|dl-cdn.alpinelinux.org/edge/|dl-cdn.alpinelinux.org/alpine/edge/|g; s|^/mnt/pmbootstrap/packages|#/mnt/pmbootstrap/packages|g' /etc/apk/repositories 2>/dev/null || true
        grep -q "{branch}/main" /etc/apk/repositories || echo "{mirror}/{branch}/main" >> /etc/apk/repositories
        grep -q "{branch}/community" /etc/apk/repositories || echo "{mirror}/{branch}/community" >> /etc/apk/repositories
    fi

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
                apk add "$opt" >/dev/null 2>&1 || echo "  [aviso] pacote opcional indisponivel em armv7: $opt"
            done
        fi
    fi
    rm -rf /var/cache/apk/* 2>/dev/null || true
    find /etc/init.d /etc/runlevels /etc/conf.d -exec touch -d "2025-01-01 00:00:00" {{}} + 2>/dev/null || true
elif command -v apt-get >/dev/null 2>&1; then
    echo ">>> [3/6] Instalando pacotes Debian/Armbian..."
    apt-get update || true
    if [ -n "{deb_req}" ]; then
        DEBIAN_FRONTEND=noninteractive apt-get install -y {deb_req} || true
    fi
    for opt in {deb_opt}; do
        DEBIAN_FRONTEND=noninteractive apt-get install -y "$opt" >/dev/null 2>&1 || echo "  [aviso] opcional indisponivel: $opt"
    done
fi

if [ -x /bin/bash ]; then
    sed -i "s|^\(${{BTV_USER}}:[^:]*:[^:]*:[^:]*:[^:]*:[^:]*:\).*|\1/bin/bash|" /etc/passwd 2>/dev/null || true
    if [ ! -f "/home/$BTV_USER/.bashrc" ]; then
        cat << 'EOF_BASHRC' > "/home/$BTV_USER/.bashrc"
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PS1='\u@\h:\w\$ '
[ -f /usr/share/bash-completion/bash_completion ] && . /usr/share/bash-completion/bash_completion
EOF_BASHRC
        chown "${{USER_UID}}:${{USER_GID}}" "/home/$BTV_USER/.bashrc" 2>/dev/null || true
    fi
fi

echo ">>> [5/6] Aplicando HDMI, sysctl, tema e servicos..."
sysctl -p /etc/sysctl.conf >/dev/null 2>&1 || true
/usr/local/bin/btv-hdmi-init 2>/dev/null || true
if [ -x /etc/init.d/btv-performance ]; then
    /etc/init.d/btv-performance restart 2>/dev/null || true
fi
if [ -x /etc/init.d/btv-ir-remote ]; then
    /etc/init.d/btv-ir-remote restart 2>/dev/null || true
fi

if [ "$NEED_X_RESTART" -eq 1 ]; then
    echo ">>> Reiniciando sessao X11 antiga para usuario '$BTV_USER' (UID $USER_UID)..."
    killall -TERM e16 tint2 pcmanfm Xorg X btv-theme-switcher eesh 2>/dev/null || true
    sleep 1
    rm -f "/home/$BTV_USER/.Xauthority" /home/"$BTV_USER"/.serverauth.* /tmp/.X0-lock /tmp/.X11-unix/X0 2>/dev/null || true
    TTY1_PIDS=$(ps_all pid,tty | awk '($2=="tty1" || $2=="/dev/tty1") {{print $1}}')
    if [ -z "$TTY1_PIDS" ]; then
        TTY1_PIDS=$(ps_all pid,args | awk '/tty1/ && !/awk/ {{print $1}}')
    fi
    if [ -n "$TTY1_PIDS" ]; then
        kill -HUP $TTY1_PIDS 2>/dev/null || true
        sleep 1
        kill -KILL $TTY1_PIDS 2>/dev/null || true
    fi
    kill -HUP 1 2>/dev/null || true
elif pidof Xorg >/dev/null 2>&1 || pidof X >/dev/null 2>&1; then
    export DISPLAY=:0
    if command -v su-exec >/dev/null 2>&1; then
        su-exec "$BTV_USER" /usr/local/bin/btv-theme-switcher >/dev/null 2>&1 || true
        killall pcmanfm tint2 2>/dev/null || true
        XAUTHORITY="/home/$BTV_USER/.Xauthority" XDG_RUNTIME_DIR="/run/user/$USER_UID" su-exec "$BTV_USER" nohup pcmanfm --desktop >/dev/null 2>&1 &
        XAUTHORITY="/home/$BTV_USER/.Xauthority" XDG_RUNTIME_DIR="/run/user/$USER_UID" su-exec "$BTV_USER" nohup tint2 >/dev/null 2>&1 &
    fi
fi

echo ">>> [6/6] Finalizando..."
sync
echo "[OTA_COMMIT_SUCCESS] host=$BTV_HOST user=$BTV_USER"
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

pub fn build_ota_tar_gz(ctx: &AppContext) -> Result<Vec<u8>> {
    let tmp_stage = std::env::temp_dir().join(format!("btv_ota_stage_{}", std::process::id()));
    render_to_dir(ctx, &tmp_stage)?;

    let apply_sh = build_apply_ota_script(ctx).replace("\r\n", "\n");
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut tar = Builder::new(encoder);

    append_bytes_to_tar(&mut tar, "apply_ota.sh", apply_sh.as_bytes(), 0o755)?;

    let rootfs = tmp_stage.join("rootfs");
    for entry in WalkDir::new(&rootfs).min_depth(1) {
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
        } else if rel_unix.ends_with("/authorized_keys") {
            0o600
        } else {
            0o644
        };
        append_bytes_to_tar(&mut tar, &rel_unix, &data, mode)?;
    }

    let gz = tar.into_inner()?;
    let bytes = gz.finish()?;
    let _ = fs::remove_dir_all(&tmp_stage);
    Ok(bytes)
}

pub fn run_ota(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    dry_run: bool,
    out_opt: Option<&Path>,
) -> Result<()> {
    let payload = build_ota_tar_gz(ctx)?;
    if dry_run {
        let out_path = out_opt
            .map(PathBuf::from)
            .unwrap_or_else(|| ctx.root.join(".btv").join("ota-dry-run.tar.gz"));
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&out_path, &payload)?;
        println!(
            "[ota-dry-run] Pacote OTA gerado ({} bytes) em '{}'",
            payload.len(),
            out_path.display()
        );
        return Ok(());
    }

    let target_ip = match host_opt {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            if let Some(found) = discover_box(ctx, None)? {
                found
            } else {
                resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
            }
        }
    };

    println!(
        "[ota] Enviando pacote OTA ({} bytes) para {}@{}...",
        payload.len(),
        ctx.config.device.user,
        target_ip
    );

    let remote_exec = if ctx.config.device.user == "root" {
        "cat > /tmp/btv_ota_payload.tar.gz && rm -rf /tmp/btv_ota && mkdir -p /tmp/btv_ota && tar -xzf /tmp/btv_ota_payload.tar.gz -C /tmp/btv_ota && rm -f /tmp/btv_ota_payload.tar.gz && sh /tmp/btv_ota/apply_ota.sh".to_string()
    } else {
        let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");
        format!(
            "cat > /tmp/btv_ota_payload.tar.gz && printf '%s\\n' '{pw}' | sudo -S sh -c 'rm -rf /tmp/btv_ota && mkdir -p /tmp/btv_ota && tar -xzf /tmp/btv_ota_payload.tar.gz -C /tmp/btv_ota && rm -f /tmp/btv_ota_payload.tar.gz && sh /tmp/btv_ota/apply_ota.sh'"
        )
    };

    let output = stream_bytes_ssh(&target_ip, &ctx.config.device, &payload, &remote_exec)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    println!("{stdout}");
    if !stderr.trim().is_empty() {
        eprintln!("{stderr}");
    }

    if !stdout.contains("OTA_COMMIT_SUCCESS") {
        bail!("OTA did not reach [OTA_COMMIT_SUCCESS] (exit status: {})", output.status);
    }

    ctx.state.last_discovered_ip = target_ip;
    ctx.state.last_ota_at = Utc::now().to_rfc3339();
    ctx.state.last_board = ctx.board.id.clone();
    ctx.save_state()?;
    println!("[ota] OTA aplicado e confirmado com sucesso!");
    Ok(())
}

use std::path::PathBuf;
