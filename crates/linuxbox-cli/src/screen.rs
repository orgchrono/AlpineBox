use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::ValueEnum;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_remote_python};

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ScreenMode {
    Auto,
    Kodi,
    Drm,
    X11,
    Obs,
}

impl ScreenMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kodi => "kodi",
            Self::Drm => "drm",
            Self::X11 => "x11",
            Self::Obs => "obs",
        }
    }
}

/// Decodes RFC 4648 base64 payloads, ignoring ASCII whitespace/line breaks.
pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if !cleaned.len().is_multiple_of(4) {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsInvalidBase64Len,
                &[("len", &cleaned.len().to_string())],
            )
        );
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    let (chunks, _) = cleaned.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = (idx + 1) * 4 == cleaned.len();
        let a = val(chunk[0]).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Char,
                    &[("block", &idx.to_string()), ("pos", "0")],
                )
            )
        })?;
        let b = val(chunk[1]).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Char,
                    &[("block", &idx.to_string()), ("pos", "1")],
                )
            )
        })?;
        if chunk[2] == b'=' {
            if chunk[3] != b'=' || !is_last {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsInvalidBase64Pad,
                        &[("block", &idx.to_string())],
                    )
                );
            }
            out.push((a << 2) | (b >> 4));
            continue;
        }
        let c = val(chunk[2]).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Char,
                    &[("block", &idx.to_string()), ("pos", "2")],
                )
            )
        })?;
        if chunk[3] == b'=' {
            if !is_last {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsInvalidBase64Pad,
                        &[("block", &idx.to_string())],
                    )
                );
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            continue;
        }
        let d = val(chunk[3]).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Char,
                    &[("block", &idx.to_string()), ("pos", "3")],
                )
            )
        })?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    Ok(out)
}

fn build_remote_capture_py(mode: ScreenMode, kodi_user: &str) -> String {
    let mode_str = mode.as_str();
    let ipc_dir = linuxbox_schema::DEFAULTS.paths.kodi_ipc_dir.as_str();
    let action_path = linuxbox_schema::DEFAULTS.paths.kodi_action_file.as_str();
    format!(
        r#"import base64, json, os, shutil, struct, subprocess, time, zlib

REQ_MODE = {mode_str:?}
BOX_USER = {kodi_user:?}
IPC_DIR = {ipc_dir:?}
ACTION_PATH = {action_path:?}
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"

def pids_of(name):
    res = subprocess.run(["pgrep", "-x", name], capture_output=True, text=True)
    return res.returncode == 0 and bool(res.stdout.strip())

def detect_mode():
    if REQ_MODE != "auto":
        return REQ_MODE
    if pids_of("kodi-gbm") or pids_of("kodi.bin"):
        return "kodi"
    if pids_of("Xorg") or pids_of("X"):
        return "x11"
    return "drm"

def capture_kodi():
    import pwd
    shot_path = "/tmp/linuxbox-shot.png"
    ipc_dir = IPC_DIR
    action_path = ACTION_PATH
    os.makedirs(ipc_dir, exist_ok=True)
    try:
        pw = pwd.getpwnam(BOX_USER)
        uid, gid = pw.pw_uid, pw.pw_gid
    except KeyError:
        uid, gid = os.getuid(), os.getgid()
    try:
        os.chown(ipc_dir, uid, gid)
        os.chmod(ipc_dir, 0o755)
    except OSError:
        pass
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    payload = {{"builtin": f"TakeScreenshot({{shot_path}})", "label": ""}}
    tmp_act = action_path + ".tmp"
    with open(tmp_act, "w", encoding="utf-8") as fh:
        json.dump(payload, fh)
    try:
        os.chown(tmp_act, uid, gid)
        os.chmod(tmp_act, 0o644)
    except OSError:
        pass
    os.replace(tmp_act, action_path)
    try:
        os.chown(action_path, uid, gid)
        os.chmod(action_path, 0o644)
    except OSError:
        pass

    deadline = time.time() + 8.0
    last_len = -1
    while time.time() < deadline:
        if os.path.isfile(shot_path):
            try:
                sz = os.path.getsize(shot_path)
                if sz > 64 and sz == last_len:
                    data = open(shot_path, "rb").read()
                    if data.startswith(PNG_MAGIC):
                        try:
                            os.unlink(shot_path)
                        except OSError:
                            pass
                        return data
                last_len = sz
            except OSError:
                pass
        time.sleep(0.25)

    tail = ""
    klog = f"/home/{{BOX_USER}}/.kodi/temp/kodi.log"
    if os.path.isfile(klog):
        try:
            lines = open(klog, "r", encoding="utf-8", errors="ignore").read().splitlines()
            tail = " | ".join(lines[-5:])
        except OSError:
            pass
    raise RuntimeError(f"Timeout waiting for Kodi TakeScreenshot at {{shot_path}} (tail: {{tail}})")

def capture_x11():
    shot_path = "/tmp/linuxbox-x11-shot.png"
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    su_exec = shutil.which("su-exec")
    tool = shutil.which("scrot") or shutil.which("import")
    if not tool:
        raise RuntimeError("Neither scrot nor ImageMagick 'import' is installed for X11 capture")
    cmd = ["scrot", "-o", shot_path] if os.path.basename(tool) == "scrot" else ["import", "-window", "root", shot_path]
    if os.geteuid() == 0 and su_exec and BOX_USER:
        cmd = [su_exec, BOX_USER, "env", "DISPLAY=:0", f"XAUTHORITY=/home/{{BOX_USER}}/.Xauthority"] + cmd
    else:
        os.environ.setdefault("DISPLAY", ":0")
        os.environ.setdefault("XAUTHORITY", f"/home/{{BOX_USER}}/.Xauthority")
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0 or not os.path.isfile(shot_path):
        raise RuntimeError(f"X11 capture failed (rc={{res.returncode}}): {{res.stderr.strip()}}")
    data = open(shot_path, "rb").read()
    try:
        os.unlink(shot_path)
    except OSError:
        pass
    return data

def _png_chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

def encode_rgb24_png(width, height, rgb_rows):
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raw = bytearray()
    for row in rgb_rows:
        raw.append(0)
        raw.extend(row)
    idat = zlib.compress(bytes(raw), level=6)
    return PNG_MAGIC + _png_chunk(b"IHDR", ihdr) + _png_chunk(b"IDAT", idat) + _png_chunk(b"IEND", b"")

def capture_drm():
    vsz = open("/sys/class/graphics/fb0/virtual_size").read().strip()
    bpp = int(open("/sys/class/graphics/fb0/bits_per_pixel").read().strip())
    stride_path = "/sys/class/graphics/fb0/stride"
    width, height = [int(x) for x in vsz.split(",")[:2]]
    stride = int(open(stride_path).read().strip()) if os.path.exists(stride_path) else width * (bpp // 8)
    raw = open("/dev/fb0", "rb").read(stride * height)
    rows = []
    for y in range(height):
        line = raw[y * stride : y * stride + width * (bpp // 8)]
        if bpp == 32:
            out = bytearray(width * 3)
            out[0::3] = line[2::4]
            out[1::3] = line[1::4]
            out[2::3] = line[0::4]
            rows.append(bytes(out))
        elif bpp == 24:
            out = bytearray(width * 3)
            out[0::3] = line[2::3]
            out[1::3] = line[1::3]
            out[2::3] = line[0::3]
            rows.append(bytes(out))
        elif bpp == 16:
            out = bytearray()
            for x in range(0, len(line), 2):
                px = int.from_bytes(line[x : x + 2], "little")
                out.extend((((px >> 11) & 0x1F) * 255 // 31, ((px >> 5) & 0x3F) * 255 // 63, (px & 0x1F) * 255 // 31))
            rows.append(bytes(out))
        else:
            raise RuntimeError(f"Unsupported /dev/fb0 bpp={{bpp}}")
    return encode_rgb24_png(width, height, rows)

eff_mode = detect_mode()
if eff_mode == "kodi":
    png = capture_kodi()
elif eff_mode == "x11":
    png = capture_x11()
elif eff_mode == "drm":
    png = capture_drm()
else:
    raise RuntimeError(f"Unsupported remote screen mode: {{eff_mode}}")

print("LINUXBOX_SCREEN_MODE:" + eff_mode)
print("LINUXBOX_SCREEN_PNG_B64:" + base64.b64encode(png).decode("ascii"))
"#
    )
}

pub fn run_screen(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    mode: ScreenMode,
    out_opt: Option<&Path>,
    obs_url_opt: Option<&str>,
) -> Result<PathBuf> {
    let out_path = out_opt
        .map(PathBuf::from)
        .unwrap_or_else(|| ctx.root.join(&linuxbox_schema::DEFAULTS.paths.out_relpath).join("screen.png"));
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    if mode == ScreenMode::Obs {
        if let Some(obs_url) = obs_url_opt.filter(|u| !u.trim().is_empty()) {
            let trimmed = obs_url.trim();
            let st = Command::new("curl")
                .args(["-fsSL", "--connect-timeout", "5", "-o"])
                .arg(&out_path)
                .arg(trimmed)
                .status()
                .context("Failed to execute curl for --obs-url")?;
            if !st.success() {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsObsHttpFailed,
                        &[("status", &st.to_string()), ("url", trimmed)],
                    )
                );
            }
            let bytes = fs::read(&out_path)?;
            if !bytes.starts_with(PNG_MAGIC) {
                bail!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsObsNotPng,
                        &[("url", trimmed)],
                    )
                );
            }
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliScreenObsSaved,
                    &[
                        ("path", &out_path.display().to_string()),
                        ("bytes", &bytes.len().to_string()),
                    ],
                )
            );
            return Ok(out_path);
        }
        let obs_port = linuxbox_schema::DEFAULTS.network.obs_websocket_port;
        println!("==================================================================");
        println!(" {}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsHeader));
        println!("==================================================================");
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliScreenObsStep1,
                &[("port", &obs_port.to_string())],
            )
        );
        println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsStep2));
        println!("       linuxbox screen --mode obs --obs-url http://127.0.0.1:{obs_port}/snapshot.png");
        println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsStep3));
        println!("       linuxbox screen --mode kodi --host <IP>");
        println!("==================================================================");
        return Ok(out_path);
    }

    let ip = match host_opt {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            if let (Some(found), _) = discover_box_with_options(ctx, None, true)? {
                found
            } else {
                resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
            }
        }
    };

    let py = build_remote_capture_py(mode, &ctx.config.device.user);
    let out = run_remote_python(&ip, &ctx.config.device, &py, true)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsScreenCaptureFailed,
                &[
                    ("host", &ip),
                    ("status", &out.status.to_string()),
                    ("stderr", stderr.trim()),
                ],
            )
        );
    }

    let eff_mode = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_SCREEN_MODE:"))
        .map(str::trim)
        .unwrap_or(mode.as_str());
    let b64 = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_SCREEN_PNG_B64:"))
        .map(str::trim)
        .ok_or_else(|| anyhow::anyhow!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsScreenMissingMarker)))?;
    let png = decode_base64(b64)?;
    if !png.starts_with(PNG_MAGIC) {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsScreenInvalidPng,
                &[("len", &png.len().to_string())],
            )
        );
    }
    fs::write(&out_path, &png)?;
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliScreenSaved,
            &[
                ("mode", eff_mode),
                ("path", &out_path.display().to_string()),
                ("bytes", &png.len().to_string()),
            ],
        )
    );
    Ok(out_path)
}
