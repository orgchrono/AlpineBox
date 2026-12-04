#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

pub const DEFAULT_WEB_HUB_PORT: u16 = 8080;
pub const DEFAULT_KODI_RPC_PORT: u16 = 8085;
pub const DEFAULT_SARADC_THRESHOLD: i32 = 120;
pub const DEFAULT_MASKROM_HOLD_SEC: f64 = 5.0;
pub const DEFAULT_THERMAL_HIGH_C: i32 = 88;
pub const DEFAULT_THERMAL_CLEAR_C: i32 = 82;

pub static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
pub static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
extern "C" fn handle_stop_sig(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
extern "C" fn handle_reload_sig(_sig: libc::c_int) {
    RELOAD_REQUESTED.store(true, Ordering::SeqCst);
}

pub fn install_signal_handlers() {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut sa_stop: libc::sigaction = std::mem::zeroed();
        sa_stop.sa_sigaction = handle_stop_sig as *const () as usize;
        libc::sigemptyset(&mut sa_stop.sa_mask);
        sa_stop.sa_flags = 0;
        libc::sigaction(libc::SIGTERM, &sa_stop, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &sa_stop, std::ptr::null_mut());

        let mut sa_hup: libc::sigaction = std::mem::zeroed();
        sa_hup.sa_sigaction = handle_reload_sig as *const () as usize;
        libc::sigemptyset(&mut sa_hup.sa_mask);
        sa_hup.sa_flags = 0;
        libc::sigaction(libc::SIGHUP, &sa_hup, std::ptr::null_mut());

        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

pub fn take_reload_flag() -> bool {
    RELOAD_REQUESTED.swap(false, Ordering::SeqCst)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub constants: Value,
    pub i18n: Value,
    pub user: String,
    pub board_soc: String,
    pub locale: String,
    pub web_hub_port: u16,
    pub kodi_rpc_host: String,
    pub kodi_rpc_port: u16,
    pub kodi_rpc_timeout_ms: u64,
    pub power_state_file: String,
    pub session_mode_file: String,
    pub standby_hold_file: String,
    pub ir_keymap_path: String,
    pub ir_actions_path: String,
    pub ir_overrides_path: String,
    pub ir_last_events_path: String,
    pub ir_learning_lock_path: String,
    pub kodi_action_file: String,
    pub led_ctl_bin: String,
    pub mode_switch_bin: String,
    pub settings_gui_bin: String,
    pub app_menu_bin: String,
    pub open_url_bin: String,
    pub web_hub_bin: String,
    pub power_scancodes: Vec<u64>,
    pub mode_toggle_scancodes: Vec<u64>,
    pub ir_power_action: String,
    pub triple_tap_window_ms: u64,
    pub min_tap_gap_ms: u64,
    pub action_debounce_ms: u64,
    pub mode_switch_debounce_ms: u64,
    pub mouse_step_px: i32,
    pub saradc_threshold: i32,
    pub maskrom_hold_sec: f64,
    pub allow_destructive_maskrom: bool,
    pub thermal_warn_high_mc: i32,
    pub thermal_warn_clear_mc: i32,
}

impl RuntimeConfig {
    pub fn load() -> Self {
        let constants = load_json_file("/etc/linuxbox/constants.json");
        let i18n = load_json_file("/etc/linuxbox/i18n.json");

        let paths = constants.get("paths").unwrap_or(&Value::Null);
        let defs = constants.get("defaults").unwrap_or(&Value::Null);
        let net = constants.get("network").unwrap_or(&Value::Null);
        let ir = constants.get("ir").unwrap_or(&Value::Null);
        let hw = constants.get("hardware").unwrap_or(&Value::Null);

        let runtime_env_path = json_str(paths, "runtime_env", "/etc/linuxbox/runtime.env");
        let mut env_map = parse_env_file(&runtime_env_path);
        if env_map.is_empty() && runtime_env_path == "/etc/linuxbox/runtime.env" {
            env_map = parse_env_file("/etc/btv/runtime.env");
        }

        let user = env_get(&env_map, "LINUXBOX_USER", "BTV_USER")
            .unwrap_or_else(|| json_str(defs, "user", "box"));
        let board_soc = env_get(&env_map, "LINUXBOX_BOARD_SOC", "BTV_BOARD_SOC")
            .unwrap_or_else(|| detect_board_soc(None));
        let locale = env_get(&env_map, "LINUXBOX_LOCALE", "BTV_LOCALE")
            .unwrap_or_else(|| json_str(defs, "locale", "en_US.UTF-8"));

        let def_hub_port = json_u64(net, "web_hub_port", u64::from(DEFAULT_WEB_HUB_PORT)) as u16;
        let web_hub_port = env_get(&env_map, "LINUXBOX_WEB_HUB_PORT", "BTV_WEB_HUB_PORT")
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(def_hub_port);

        let kodi_rpc_host = json_str(net, "kodi_jsonrpc_host", "127.0.0.1");
        let kodi_rpc_port = json_u64(net, "kodi_jsonrpc_port", u64::from(DEFAULT_KODI_RPC_PORT)) as u16;
        let kodi_rpc_timeout_ms = json_u64(ir, "kodi_jsonrpc_timeout_ms", 1500).max(300);

        let rc_dir = json_str(paths, "rc_keymaps_dir", "/etc/rc_keymaps");
        let km_fallback = json_str(defs, "keymap_file_fallback", "linuxbox_remote.toml");
        let ir_keymap_path = env_get(&env_map, "LINUXBOX_IR_KEYMAP", "BTV_IR_KEYMAP")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}/{}", rc_dir.trim_end_matches('/'), km_fallback));

        let ir_actions_path = env_get(&env_map, "LINUXBOX_IR_ACTIONS_FILE", "BTV_IR_ACTIONS_FILE")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| json_str(paths, "ir_actions_json", "/etc/linuxbox/ir-actions.json"));

        let power_raw = env_get(&env_map, "LINUXBOX_POWER_SCANCODES", "BTV_POWER_SCANCODES")
            .unwrap_or_else(|| "0x140,0x145,0x40,0x00ff40,0xfe0140,0xfb0408,0x40404d".into());
        let mode_raw = env_get(&env_map, "LINUXBOX_MODE_TOGGLE_SCANCODES", "BTV_MODE_TOGGLE_SCANCODES")
            .unwrap_or_default();

        let ir_power_action = env_get(&env_map, "LINUXBOX_IR_POWER_ACTION", "BTV_IR_POWER_ACTION")
            .map(|s| s.to_ascii_lowercase())
            .filter(|s| matches!(s.as_str(), "standby_3tap_poweroff" | "standby_toggle" | "poweroff"))
            .unwrap_or_else(|| "standby_3tap_poweroff".into());

        let def_win_ms = json_u64(ir, "triple_tap_window_ms", 3000);
        let triple_tap_window_ms = env_get(
            &env_map,
            "LINUXBOX_POWER_TRIPLE_TAP_WINDOW_MS",
            "BTV_POWER_TRIPLE_TAP_WINDOW_MS",
        )
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(def_win_ms)
        .clamp(500, 10_000);

        let min_tap_gap_ms = json_u64(ir, "min_tap_gap_ms", 220).max(50);
        let action_debounce_ms = json_u64(ir, "action_debounce_ms", 350).max(50);
        let mode_switch_debounce_ms = json_u64(ir, "mode_switch_debounce_ms", 2000).max(200);
        let mouse_step_px = json_u64(ir, "mouse_step_px", 18).clamp(2, 120) as i32;

        let def_saradc = json_i64(hw, "saradc_threshold", i64::from(DEFAULT_SARADC_THRESHOLD)) as i32;
        let saradc_threshold = env_get(&env_map, "LINUXBOX_SARADC_THRESHOLD", "BTV_SARADC_THRESHOLD")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(def_saradc);

        let def_hold = json_u64(hw, "maskrom_hold_sec", DEFAULT_MASKROM_HOLD_SEC as u64) as f64;
        let maskrom_hold_sec = env_get(&env_map, "LINUXBOX_MASKROM_HOLD_SEC", "BTV_MASKROM_HOLD_SEC")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(def_hold)
            .max(3.0);

        let allow_destructive_maskrom = env_get(
            &env_map,
            "LINUXBOX_ALLOW_DESTRUCTIVE_MASKROM",
            "BTV_ALLOW_DESTRUCTIVE_MASKROM",
        )
        .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);

        let def_high_c = json_i64(hw, "thermal_warn_high_c", i64::from(DEFAULT_THERMAL_HIGH_C)) as i32;
        let def_clear_c = json_i64(hw, "thermal_warn_clear_c", i64::from(DEFAULT_THERMAL_CLEAR_C)) as i32;
        let high_c = env_get(&env_map, "LINUXBOX_THERMAL_WARN_HIGH_C", "BTV_THERMAL_WARN_HIGH_C")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(def_high_c)
            .clamp(60, 105);
        let clear_c = env_get(&env_map, "LINUXBOX_THERMAL_WARN_CLEAR_C", "BTV_THERMAL_WARN_CLEAR_C")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(def_clear_c)
            .clamp(50, high_c - 2);

        let power_state_file = json_str(paths, "power_state_file", "/run/linuxbox_power_state");
        let session_mode_file = json_str(paths, "session_mode_file", "/run/linuxbox-session-mode");
        let standby_hold_file = json_str(paths, "standby_hold_file", "/run/linuxbox_standby_hold");
        let ir_overrides_path = json_str(paths, "ir_overrides_file", "/etc/linuxbox/ir-overrides.json");
        let ir_last_events_path = json_str(paths, "ir_last_events_file", "/run/linuxbox-ir-last.json");
        let ir_learning_lock_path =
            json_str(paths, "ir_learning_lock_file", "/run/linuxbox-ir-learning.lock");
        let kodi_action_file = json_str(paths, "kodi_action_file", "/tmp/linuxbox-kodi-ipc/action.json");
        let led_ctl_bin = json_str(paths, "led_ctl_bin", "/usr/local/bin/led-ctl");
        let mode_switch_bin = json_str(paths, "mode_switch_bin", "/usr/local/bin/mode-switch");
        let settings_gui_bin = json_str(paths, "settings_gui_bin", "/usr/local/bin/settings-gui");
        let app_menu_bin = json_str(paths, "app_menu_bin", "/usr/local/bin/app-menu");
        let open_url_bin = json_str(paths, "open_url_bin", "/usr/local/bin/open-url");
        let web_hub_bin = json_str(paths, "web_hub_bin", "/usr/local/bin/web-hub");

        Self {
            constants,
            i18n,
            user,
            board_soc,
            locale,
            web_hub_port,
            kodi_rpc_host,
            kodi_rpc_port,
            kodi_rpc_timeout_ms,
            power_state_file,
            session_mode_file,
            standby_hold_file,
            ir_keymap_path,
            ir_actions_path,
            ir_overrides_path,
            ir_last_events_path,
            ir_learning_lock_path,
            kodi_action_file,
            led_ctl_bin,
            mode_switch_bin,
            settings_gui_bin,
            app_menu_bin,
            open_url_bin,
            web_hub_bin,
            power_scancodes: parse_scancode_csv(&power_raw),
            mode_toggle_scancodes: parse_scancode_csv(&mode_raw),
            ir_power_action,
            triple_tap_window_ms,
            min_tap_gap_ms,
            action_debounce_ms,
            mode_switch_debounce_ms,
            mouse_step_px,
            saradc_threshold,
            maskrom_hold_sec,
            allow_destructive_maskrom,
            thermal_warn_high_mc: high_c * 1000,
            thermal_warn_clear_mc: clear_c * 1000,
        }
    }

    pub fn i18n_ir(&self, key: &str, default_text: &str) -> String {
        self.i18n_msg("ir", key, default_text)
    }

    /// Looks up `messages.<locale>.<section>.<key>` in `/etc/linuxbox/i18n.json` with `en-US` fallback.
    pub fn i18n_msg(&self, section: &str, key: &str, default_text: &str) -> String {
        let lang_env = std::env::var("LINUXBOX_LANG").ok();
        let def_lang = self
            .constants
            .get("defaults")
            .and_then(|d| d.get("lang"))
            .and_then(Value::as_str);
        let tag = lang_env
            .as_deref()
            .and_then(normalize_lang)
            .or_else(|| normalize_lang(&self.locale))
            .or_else(|| def_lang.and_then(normalize_lang))
            .unwrap_or("en-US");

        let msgs = self.i18n.get("messages").unwrap_or(&Value::Null);
        msgs.get(tag)
            .and_then(|l| l.get(section))
            .and_then(|s| s.get(key))
            .and_then(Value::as_str)
            .or_else(|| {
                msgs.get("en-US")
                    .and_then(|l| l.get(section))
                    .and_then(|s| s.get(key))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(if default_text.is_empty() { key } else { default_text })
            .to_string()
    }
}

fn normalize_lang(raw: &str) -> Option<&'static str> {
    let head = raw.trim().split('.').next()?.replace('_', "-").to_ascii_lowercase();
    if head == "pt" || head.starts_with("pt-") {
        Some("pt-BR")
    } else if head == "es" || head.starts_with("es-") {
        Some("es-ES")
    } else if head == "en" || head.starts_with("en-") {
        Some("en-US")
    } else {
        None
    }
}

fn json_str(obj: &Value, key: &str, default_val: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_val)
        .to_string()
}

fn json_u64(obj: &Value, key: &str, default_val: u64) -> u64 {
    obj.get(key).and_then(Value::as_u64).unwrap_or(default_val)
}

fn json_i64(obj: &Value, key: &str, default_val: i64) -> i64 {
    obj.get(key).and_then(Value::as_i64).unwrap_or(default_val)
}

pub fn load_json_file(path: &str) -> Value {
    let Ok(txt) = fs::read_to_string(path) else {
        return Value::Null;
    };
    serde_json::from_str(&txt).unwrap_or(Value::Null)
}

pub fn parse_env_file(path: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(txt) = fs::read_to_string(path) else {
        return map;
    };
    for raw in txt.lines() {
        let ln = raw.trim();
        if ln.is_empty() || ln.starts_with('#') {
            continue;
        }
        let Some((k, v)) = ln.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if !key.is_empty() {
            map.insert(key.to_string(), val.clone());
            if let Some(rest) = key.strip_prefix("BTV_") {
                map.entry(format!("LINUXBOX_{rest}")).or_insert(val);
            }
        }
    }
    map
}

fn env_get(map: &BTreeMap<String, String>, primary: &str, legacy: &str) -> Option<String> {
    std::env::var(primary)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var(legacy)
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| map.get(primary).cloned().filter(|s| !s.is_empty()))
        .or_else(|| map.get(legacy).cloned().filter(|s| !s.is_empty()))
}

pub fn parse_int_auto(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

pub fn parse_scancode_csv(csv: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for tok in csv.split(',') {
        if let Some(val) = parse_int_auto(tok)
            && !out.contains(&val)
        {
            out.push(val);
        }
    }
    out
}

pub fn detect_board_soc(explicit: Option<&str>) -> String {
    if let Some(s) = explicit
        && !s.trim().is_empty()
    {
        return s.trim().to_string();
    }
    if let Ok(env_soc) = std::env::var("LINUXBOX_BOARD_SOC")
        && !env_soc.trim().is_empty()
    {
        return env_soc.trim().to_string();
    }
    for rt in ["/etc/linuxbox/runtime.env", "/etc/btv/runtime.env"] {
        let map = parse_env_file(rt);
        if let Some(v) = map.get("LINUXBOX_BOARD_SOC")
            && !v.trim().is_empty()
        {
            return v.trim().to_string();
        }
    }
    if let Ok(bytes) = fs::read("/proc/device-tree/compatible") {
        let joined: String = bytes
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        if !joined.trim().is_empty() {
            return joined;
        }
    }
    String::new()
}

pub fn is_rk322x_soc(explicit: Option<&str>) -> bool {
    let val = detect_board_soc(explicit);
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    low.starts_with("rk322") || low.contains("rockchip,rk322")
}

pub fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn unix_now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn atomic_write_file(path: impl AsRef<Path>, bytes: &[u8], mode_octal: u32) -> std::io::Result<()> {
    let target = path.as_ref();
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tmp");
    let tmp = target.with_file_name(format!(".{file_name}.tmp.{pid}"));
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode_octal));
    }
    #[cfg(not(unix))]
    let _ = mode_octal;
    fs::rename(tmp, target)
}

pub fn write_pid_file(path: &str) {
    let content = format!("{}\n", std::process::id());
    let _ = atomic_write_file(path, content.as_bytes(), 0o644);
}

pub fn is_linuxtv_mode(primary_path: &str) -> bool {
    for cand in [primary_path, "/run/btv-session-mode"] {
        if let Some(txt) = read_trimmed(cand) {
            return txt.eq_ignore_ascii_case("linuxtv");
        }
    }
    false
}

pub fn port_open(host: &str, port: u16, timeout_ms: u64) -> bool {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    let Some(addr) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms.max(20))).is_ok()
}

pub fn kodi_jsonrpc(
    host: &str,
    port: u16,
    method: &str,
    params: Option<Value>,
    timeout_ms: u64,
) -> Result<Value, String> {
    let mut payload = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "id": 1
    });
    if let Some(p) = params {
        payload["params"] = p;
    }
    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let addr: SocketAddr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "cannot resolve kodi address".to_string())?;

    let timeout = Duration::from_millis(timeout_ms.max(100));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let req = format!(
        "POST /jsonrpc HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(&body).map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let body_bytes = extract_http_body(&raw)?;
    let parsed: Value = serde_json::from_slice(&body_bytes).map_err(|e| e.to_string())?;
    if let Some(err) = parsed.get("error") {
        return Err(err.to_string());
    }
    Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
}

pub fn extract_http_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let Some(split_pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("malformed HTTP response".to_string());
    };
    let head = String::from_utf8_lossy(&raw[..split_pos]).to_ascii_lowercase();
    let rest = &raw[split_pos + 4..];
    if head.contains("transfer-encoding: chunked") {
        Ok(decode_chunked_body(rest))
    } else {
        Ok(rest.to_vec())
    }
}

fn decode_chunked_body(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx < raw.len() {
        let Some(rel_crlf) = raw[idx..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_line = String::from_utf8_lossy(&raw[idx..idx + rel_crlf]);
        let hex_len = len_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(hex_len, 16) else {
            break;
        };
        idx += rel_crlf + 2;
        if chunk_len == 0 || idx + chunk_len > raw.len() {
            break;
        }
        out.extend_from_slice(&raw[idx..idx + chunk_len]);
        idx += chunk_len + 2;
    }
    out
}

pub fn spawn_detached(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub fn resolve_user_ids(username: &str) -> (u32, u32, PathBuf) {
    if let Ok(file) = File::open("/etc/passwd") {
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 6
                && parts[0] == username
                && let (Ok(uid), Ok(gid)) = (parts[2].parse::<u32>(), parts[3].parse::<u32>())
            {
                return (uid, gid, PathBuf::from(parts[5]));
            }
        }
    }
    (0, 0, PathBuf::from(format!("/home/{username}")))
}

pub fn spawn_as_user(username: &str, prog: &str, args: &[&str]) -> bool {
    let (uid, _, home) = resolve_user_ids(username);
    let lb_rt = format!("/tmp/linuxbox-runtime-{uid}");
    let xdg_rt = if Path::new(&lb_rt).is_dir() {
        lb_rt
    } else {
        format!("/run/user/{uid}")
    };
    let home_str = home.to_string_lossy().into_owned();
    let user_xauth = home.join(".Xauthority");
    let xauth = if user_xauth.exists() {
        user_xauth.to_string_lossy().into_owned()
    } else {
        "/root/.Xauthority".to_string()
    };

    let use_su_exec = find_in_path("su-exec").is_some();
    let mut cmd = if use_su_exec {
        let mut c = Command::new("su-exec");
        c.arg(username).arg(prog).args(args);
        c
    } else {
        let mut c = Command::new(prog);
        c.args(args);
        c
    };
    cmd.env("DISPLAY", ":0")
        .env("HOME", &home_str)
        .env("XDG_RUNTIME_DIR", &xdg_rt)
        .env("XAUTHORITY", &xauth)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub fn find_in_path(bin: &str) -> Option<PathBuf> {
    let p = Path::new(bin);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn random_hex_16_bytes() -> String {
    let mut buf = [0u8; 16];
    let mut got_random = false;
    if let Ok(mut f) = File::open("/dev/urandom")
        && f.read_exact(&mut buf).is_ok()
    {
        got_random = true;
    }
    if !got_random {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = u128::from(std::process::id());
        let mix1 = nanos ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mix2 = nanos.rotate_left(37) ^ 0xA076_1D64_78BD_642F;
        buf[..16].copy_from_slice(&(mix1 ^ mix2).to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for b in buf {
        out.push(hex_nibble(b >> 4));
        out.push(hex_nibble(b & 0x0f));
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'a' + (n - 10)) as char,
        _ => '0',
    }
}

pub fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_runtime_env_and_soc_detection() {
        let tmp = std::env::temp_dir().join("lb_daemon_common_test.env");
        fs::write(
            &tmp,
            "# comment\nLINUXBOX_USER=\"box\"\nBTV_LOCALE=\"pt_BR.UTF-8\"\n",
        )
        .unwrap();
        let map = parse_env_file(tmp.to_str().unwrap());
        let _ = fs::remove_file(&tmp);
        assert_eq!(map.get("LINUXBOX_USER").map(String::as_str), Some("box"));
        assert_eq!(map.get("LINUXBOX_LOCALE").map(String::as_str), Some("pt_BR.UTF-8"));

        assert!(is_rk322x_soc(Some("RK3229")));
        assert!(!is_rk322x_soc(Some("S905X3")));
        assert!(!is_rk322x_soc(Some("H616")));
        assert!(ct_eq("abc123", "abc123"));
        assert!(!ct_eq("abc123", "abc124"));
        assert!(!ct_eq("abc", "abcd"));
        let cfg = RuntimeConfig::load();
        assert_eq!(cfg.i18n_ir("nonexistent_key", "Fallback Label"), "Fallback Label");
    }
}
