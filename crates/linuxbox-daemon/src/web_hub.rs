use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::common::{
    STOP_REQUESTED, atomic_write_file, ct_eq, kodi_jsonrpc, load_json_file, port_open,
    random_hex_16_bytes, read_trimmed, spawn_as_user, spawn_detached, RuntimeConfig,
};

const MAX_HTTP_HEAD_BYTES: usize = 32 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 256 * 1024;
const TOKEN_FILE_PATH: &str = "/run/linuxbox-web-hub.token";
const WORKER_IDLE_TIMEOUT_SEC: u64 = 60;

const HTML_CLOCK: &str = r#"<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<title>LinuxBox — Relogio Nixie</title>
<style>
body{background:#05070a;color:#ff7b00;font-family:'Courier New',monospace;display:flex;flex-direction:column;justify-content:center;align-items:center;height:100vh;margin:0;overflow:hidden}
.clock{font-size:15vw;font-weight:900;text-shadow:0 0 35px #ff5500,0 0 80px #ff2200;letter-spacing:6px}
.date{font-size:3.2vw;color:#38bdf8;margin-top:10px}
.bar{position:fixed;bottom:20px;font-size:1.4vw;color:#64748b}
a{color:#94a3b8;text-decoration:none;border:1px solid #334155;padding:6px 14px;border-radius:8px;margin-left:12px}
</style>
</head>
<body>
<div class="clock" id="clk">00:00:00</div>
<div class="date" id="dt">Carregando...</div>
<div class="bar">LinuxBox Appliance <a href="/">Voltar ao Hub</a></div>
<script>
function tick(){
  var now=new Date();
  document.getElementById('clk').textContent=now.toLocaleTimeString('pt-BR');
  document.getElementById('dt').textContent=now.toLocaleDateString('pt-BR',{weekday:'long',day:'2-digit',month:'long',year:'numeric'});
}
setInterval(tick,1000);tick();
</script>
</body>
</html>"#;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub target: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct WorkerState {
    child: Option<Child>,
}

struct HubShared {
    cfg: RuntimeConfig,
    csrf_token: String,
    worker_port: u16,
    worker: Mutex<WorkerState>,
    allowed_profiles: BTreeSet<String>,
}

pub fn run(extra_args: &[String]) -> i32 {
    let mut cfg = RuntimeConfig::load();
    let mut i = 0usize;
    while i < extra_args.len() {
        if extra_args[i] == "--port"
            && let Some(val) = extra_args.get(i + 1)
            && let Ok(p) = val.parse::<u16>()
            && p > 0
        {
            cfg.web_hub_port = p;
            i += 2;
            continue;
        }
        i += 1;
    }

    let csrf_token = std::env::var("LINUXBOX_WEB_HUB_CSRF_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(random_hex_16_bytes);

    let token_payload = format!("{csrf_token}\n");
    let _ = atomic_write_file(TOKEN_FILE_PATH, token_payload.as_bytes(), 0o600);

    let port = cfg.web_hub_port;
    let worker_port = if port <= u16::MAX - 100 {
        port + 100
    } else {
        port - 100
    };
    let allowed_profiles = load_allowed_profiles();

    let shared = Arc::new(HubShared {
        cfg,
        csrf_token,
        worker_port,
        worker: Mutex::new(WorkerState { child: None }),
        allowed_profiles,
    });

    let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(bind_addr) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("ERR: linuxbox-daemon web-hub failed to bind {bind_addr}: {err}");
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                let st = Arc::clone(&shared);
                thread::spawn(move || {
                    handle_client(stream, &st);
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                reap_worker(&shared);
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    stop_worker(&shared);
    0
}

fn load_allowed_profiles() -> BTreeSet<String> {
    let mut set: BTreeSet<String> = [
        "hub-sala",
        "jukebox",
        "nas-cloud",
        "kiosk",
        "iot-print-cam",
        "hub_sala",
        "cloud_seedbox",
        "produtividade_kiosk",
        "iot_print_cam",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    if let Value::Object(map) = load_json_file("/etc/linuxbox/profiles.json") {
        for k in map.keys() {
            set.insert(k.clone());
        }
    }
    set
}

fn reap_worker(shared: &HubShared) {
    if let Ok(mut guard) = shared.worker.lock()
        && let Some(ref mut child) = guard.child
        && matches!(child.try_wait(), Ok(Some(_)))
    {
        guard.child = None;
    }
}

fn stop_worker(shared: &HubShared) {
    if let Ok(mut guard) = shared.worker.lock()
        && let Some(ref mut child) = guard.child
    {
        let _ = child.kill();
        let _ = child.wait();
        guard.child = None;
    }
}

fn handle_client(mut stream: TcpStream, shared: &HubShared) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let req = match read_http_request(&mut stream) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err((code, msg)) => {
            send_text(&mut stream, code, "text/plain; charset=utf-8", msg);
            return;
        }
    };

    match req.method.as_str() {
        "HEAD" => {
            let ctype = head_content_type(&req.path);
            send_bytes(&mut stream, 200, "OK", ctype, None, &[]);
        }
        "GET" => match req.path.as_str() {
            "/clock" => {
                send_bytes(
                    &mut stream,
                    200,
                    "OK",
                    "text/html; charset=utf-8",
                    Some(HTML_CLOCK.as_bytes()),
                    &[],
                );
            }
            "/api/telemetry" => {
                let tele = collect_telemetry(&shared.cfg);
                let body = serde_json::to_vec(&tele).unwrap_or_else(|_| b"{}".to_vec());
                send_bytes(
                    &mut stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some(&body),
                    &[("Cache-Control", "no-store")],
                );
            }
            _ => {
                proxy_to_python_worker(stream, &req, shared);
            }
        },
        "POST" => match req.path.as_str() {
            "/api/remote" => handle_post_api_remote(&mut stream, &req, shared),
            "/action" => handle_post_action(&mut stream, &req, shared),
            "/api/leds" | "/api/settings" | "/api/accounts" | "/api/dev" => {
                if let Err((code, json_err)) = precheck_json_csrf(&req, &shared.csrf_token) {
                    send_bytes(
                        &mut stream,
                        code,
                        status_reason(code),
                        "application/json; charset=utf-8",
                        Some(json_err.as_bytes()),
                        &[],
                    );
                    return;
                }
                proxy_to_python_worker(stream, &req, shared);
            }
            _ => {
                proxy_to_python_worker(stream, &req, shared);
            }
        },
        _ => {
            send_text(&mut stream, 405, "text/plain; charset=utf-8", "Method Not Allowed");
        }
    }
}

pub fn head_content_type(path: &str) -> &'static str {
    if matches!(
        path,
        "/api/leds" | "/api/settings" | "/api/accounts" | "/api/dev" | "/api/telemetry"
    ) {
        "application/json; charset=utf-8"
    } else if matches!(
        path,
        "/api/dev/board.toml" | "/api/dev/remote.toml" | "/api/dev/logs"
    ) {
        "text/plain; charset=utf-8"
    } else if path == "/api/qr.png" {
        "image/png"
    } else {
        "text/html; charset=utf-8"
    }
}

pub type ParsedHttpHead = (String, String, String, Vec<(String, String)>, usize);

pub fn parse_http_head(raw_head: &[u8]) -> Result<ParsedHttpHead, (u16, &'static str)> {
    let head_str = String::from_utf8_lossy(raw_head);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().unwrap_or("").trim();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/").to_string();
    if method.is_empty() {
        return Err((400, "Bad Request"));
    }
    let path = target.split('?').next().unwrap_or("/").to_string();
    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for ln in lines {
        if ln.is_empty() {
            continue;
        }
        let Some((k, v)) = ln.split_once(':') else {
            continue;
        };
        let key = k.trim().to_string();
        let val = v.trim().to_string();
        if key.eq_ignore_ascii_case("content-length") {
            content_len = val.parse::<usize>().unwrap_or(0);
            if content_len > MAX_HTTP_BODY_BYTES {
                return Err((413, "Payload Too Large"));
            }
        }
        headers.push((key, val));
    }
    Ok((method, target, path, headers, content_len))
}

fn read_http_request(stream: &mut TcpStream) -> Result<Option<HttpRequest>, (u16, &'static str)> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let mut head_end = None;

    while head_end.is_none() {
        match stream.read(&mut tmp) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err((400, "Incomplete HTTP Request"));
            }
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    head_end = Some(pos);
                } else if buf.len() > MAX_HTTP_HEAD_BYTES {
                    return Err((431, "Request Header Fields Too Large"));
                }
            }
            Err(_) => return Err((408, "Request Timeout")),
        }
    }

    let split_pos = head_end.unwrap_or(0);
    let (method, target, path, headers, content_len) = parse_http_head(&buf[..split_pos])?;
    let mut body = buf[split_pos + 4..].to_vec();
    while body.len() < content_len {
        let need = (content_len - body.len()).min(tmp.len());
        match stream.read(&mut tmp[..need]) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
            Err(_) => return Err((408, "Body Read Timeout")),
        }
    }
    body.truncate(content_len);

    Ok(Some(HttpRequest {
        method,
        target,
        path,
        headers,
        body,
    }))
}

pub fn precheck_json_csrf(req: &HttpRequest, expected_csrf: &str) -> Result<Value, (u16, String)> {
    let raw = String::from_utf8_lossy(&req.body);
    let body_obj: Value = if raw.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(&raw).map_err(|_| {
            (
                400,
                serde_json::json!({"ok": false, "error": "Invalid JSON"}).to_string(),
            )
        })?
    };
    let Some(obj) = body_obj.as_object() else {
        return Err((
            400,
            serde_json::json!({"ok": false, "error": "Payload must be JSON object"}).to_string(),
        ));
    };
    let tok = req
        .header("x-csrf-token")
        .or_else(|| obj.get("token").and_then(Value::as_str))
        .unwrap_or("");
    if !ct_eq(tok, expected_csrf) {
        return Err((
            403,
            serde_json::json!({"ok": false, "error": "Invalid CSRF token"}).to_string(),
        ));
    }
    Ok(body_obj)
}

fn handle_post_api_remote(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let body_obj = match precheck_json_csrf(req, &shared.csrf_token) {
        Ok(v) => v,
        Err((code, msg)) => {
            send_bytes(
                stream,
                code,
                status_reason(code),
                "application/json; charset=utf-8",
                Some(msg.as_bytes()),
                &[],
            );
            return;
        }
    };

    let act = body_obj
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if act == "restart_kodi" {
        if spawn_detached(&shared.cfg.mode_switch_bin, &["linuxtv"]) {
            let b = serde_json::json!({"ok": true, "action": act, "dispatched": true}).to_string();
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        } else {
            let b = serde_json::json!({"ok": false, "error": "Falha ao reiniciar Kodi"}).to_string();
            send_bytes(stream, 400, "Bad Request", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        }
        return;
    }
    if act == "fstrim" {
        let ok = if is_root_uid() {
            spawn_detached("fstrim", &["/"])
        } else {
            spawn_detached("sudo", &["-n", "fstrim", "/"])
        };
        if ok {
            let b = serde_json::json!({"ok": true, "action": act, "dispatched": true}).to_string();
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        } else {
            let b = serde_json::json!({"ok": false, "error": "Falha ao executar fstrim"}).to_string();
            send_bytes(stream, 400, "Bad Request", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        }
        return;
    }

    let Some((method, params)) = map_kodi_remote_action(&act) else {
        let b = serde_json::json!({"ok": false, "error": "Acao remota invalida."}).to_string();
        send_bytes(stream, 400, "Bad Request", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        return;
    };

    match kodi_jsonrpc(
        &shared.cfg.kodi_rpc_host,
        shared.cfg.kodi_rpc_port,
        method,
        params,
        1200,
    ) {
        Ok(res) => {
            let b = serde_json::json!({
                "ok": true,
                "action": act,
                "dispatched": true,
                "kodi": res
            })
            .to_string();
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        }
        Err(_) => {
            let b = serde_json::json!({"ok": false, "error": "Kodi offline ou inacessivel."}).to_string();
            send_bytes(stream, 400, "Bad Request", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        }
    }
}

pub fn map_kodi_remote_action(act: &str) -> Option<(&'static str, Option<Value>)> {
    Some(match act {
        "up" => ("Input.Up", None),
        "down" => ("Input.Down", None),
        "left" => ("Input.Left", None),
        "right" => ("Input.Right", None),
        "select" => ("Input.Select", None),
        "back" => ("Input.Back", None),
        "home" => ("Input.Home", None),
        "context" => ("Input.ContextMenu", None),
        "info" => ("Input.Info", None),
        "play_pause" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "playpause"}))),
        "stop" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "stop"}))),
        "vol_up" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "volumeup"}))),
        "vol_down" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "volumedown"}))),
        "mute" => ("Application.SetMute", Some(serde_json::json!({"mute": "toggle"}))),
        _ => return None,
    })
}

fn handle_post_action(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let raw = String::from_utf8_lossy(&req.body);
    let form = parse_form_urlencoded(&raw);
    let tok = form.get("token").map(String::as_str).unwrap_or("");
    if !ct_eq(tok, &shared.csrf_token) {
        send_text(stream, 403, "text/plain; charset=utf-8", "Invalid CSRF token");
        return;
    }
    let op = form.get("op").map(String::as_str).unwrap_or("");
    let user = &shared.cfg.user;
    match op {
        "theme_cyber" => {
            spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-CyberDark"]);
        }
        "theme_nordic" => {
            spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-Nordic-Blue"]);
        }
        "theme_macos" => {
            spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-MacOS-Glass"]);
        }
        "theme_next" => {
            spawn_as_user(user, "/usr/local/bin/theme-switcher", &["--next"]);
        }
        "photoframe" => {
            spawn_as_user(user, "feh", &["-F", "-Z", "-D", "8", "/usr/share/backgrounds"]);
        }
        "mode_linuxtv" => {
            spawn_detached(&shared.cfg.mode_switch_bin, &["linuxtv"]);
        }
        "mode_pcbox" | "mode_desktop" => {
            spawn_detached(&shared.cfg.mode_switch_bin, &["pcbox"]);
        }
        "nmtui" | "alsamixer" | "bluetoothctl" => {
            spawn_as_user(
                user,
                "xterm",
                &["-fa", "DejaVu Sans Mono", "-fs", "11", "-e", op],
            );
        }
        "install" => {
            let prof = form.get("profile").map(String::as_str).unwrap_or("");
            if shared.allowed_profiles.contains(prof) {
                spawn_detached("/usr/local/bin/appliance-ctl", &["install", prof]);
            }
        }
        _ => {}
    }

    send_bytes(
        stream,
        303,
        "See Other",
        "text/plain; charset=utf-8",
        None,
        &[("Location", "/")],
    );
}

fn proxy_to_python_worker(mut client: TcpStream, req: &HttpRequest, shared: &HubShared) {
    let mut upstream = match ensure_and_connect_worker(shared) {
        Ok(s) => s,
        Err(err) => {
            send_text(
                &mut client,
                502,
                "text/plain; charset=utf-8",
                &format!("Web Hub worker error: {err}"),
            );
            return;
        }
    };
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = upstream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut out_head = format!("{} {} HTTP/1.1\r\n", req.method, req.target);
    let mut has_host = false;
    for (k, v) in &req.headers {
        if k.eq_ignore_ascii_case("connection") || k.eq_ignore_ascii_case("proxy-connection") {
            continue;
        }
        if k.eq_ignore_ascii_case("host") {
            has_host = true;
        }
        out_head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !has_host {
        out_head.push_str(&format!("Host: 127.0.0.1:{}\r\n", shared.worker_port));
    }
    out_head.push_str("Connection: close\r\n\r\n");

    if upstream.write_all(out_head.as_bytes()).is_err()
        || (!req.body.is_empty() && upstream.write_all(&req.body).is_err())
    {
        send_text(&mut client, 502, "text/plain; charset=utf-8", "Worker write failed");
        return;
    }
    let _ = upstream.flush();

    let mut buf = [0u8; 8192];
    while let Ok(n) = upstream.read(&mut buf) {
        if n == 0 {
            break;
        }
        if client.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = client.flush();
    let _ = client.shutdown(Shutdown::Both);
}

fn ensure_and_connect_worker(shared: &HubShared) -> Result<TcpStream, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], shared.worker_port));
    if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(120)) {
        return Ok(s);
    }

    {
        let mut guard = shared
            .worker
            .lock()
            .map_err(|_| "worker lock poisoned".to_string())?;
        let alive = guard
            .child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !alive {
            guard.child = None;
            let child = Command::new("/usr/bin/python3")
                .args([
                    &shared.cfg.web_hub_bin,
                    "--bind",
                    "127.0.0.1",
                    "--port",
                    &shared.worker_port.to_string(),
                    "--idle-timeout",
                    &WORKER_IDLE_TIMEOUT_SEC.to_string(),
                ])
                .env("LINUXBOX_WEB_HUB_CSRF_TOKEN", &shared.csrf_token)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("failed spawning python worker: {e}"))?;
            guard.child = Some(child);
        }
    }

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(150)) {
            return Ok(s);
        }
        thread::sleep(Duration::from_millis(40));
    }
    Err("python worker startup timeout".to_string())
}

pub fn collect_telemetry(cfg: &RuntimeConfig) -> Value {
    let mut mem_total = 1024u64;
    let mut mem_avail = 512u64;
    let mut swap_total = 512u64;
    let mut swap_free = 512u64;
    let mut cma_total_mb = 0u64;
    let mut cma_free_mb = 0u64;

    if let Ok(txt) = fs::read_to_string("/proc/meminfo") {
        for ln in txt.lines() {
            let Some((k, rest)) = ln.split_once(':') else {
                continue;
            };
            let kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let mb = kb / 1024;
            match k.trim() {
                "MemTotal" => mem_total = mb,
                "MemAvailable" => mem_avail = mb,
                "SwapTotal" => swap_total = mb,
                "SwapFree" => swap_free = mb,
                "CmaTotal" => cma_total_mb = mb,
                "CmaFree" => cma_free_mb = mb,
                _ => {}
            }
        }
    }
    let swap_used = swap_total.saturating_sub(swap_free);
    let mem_used = mem_total.saturating_sub(mem_avail);

    let mut zram_algo = "lz4".to_string();
    if let Some(raw_zram) = read_trimmed("/sys/block/zram0/comp_algorithm") {
        for tok in raw_zram.split_whitespace() {
            if let Some(inner) = tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                zram_algo = inner.to_string();
                break;
            }
        }
    }

    let swappiness = read_trimmed("/proc/sys/vm/swappiness")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "80".to_string());

    let uptime = read_trimmed("/proc/uptime")
        .and_then(|raw| raw.split_whitespace().next()?.parse::<f64>().ok())
        .map(|secs| {
            let s = secs.max(0.0) as u64;
            format!("{}h {}m", s / 3600, (s % 3600) / 60)
        })
        .unwrap_or_else(|| "Ativo".to_string());

    let soc_temp = read_trimmed("/sys/class/thermal/thermal_zone0/temp")
        .and_then(|s| s.parse::<f64>().ok())
        .map(|mc| format!("{:.1} C", mc / 1000.0))
        .unwrap_or_else(|| "--".to_string());

    let cpu_freq_mhz = read_trimmed("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
        .and_then(|s| s.parse::<u64>().ok())
        .map(|khz| khz / 1000);

    let (gpu_freq_mhz, gpu_gov) = read_gpu_devfreq();
    let (disk_used_gb, disk_total_gb, disk_pct) = read_root_disk_usage();

    let load_avg = read_trimmed("/proc/loadavg")
        .map(|raw| {
            let parts: Vec<&str> = raw.split_whitespace().take(3).collect();
            if parts.is_empty() {
                "--".to_string()
            } else {
                parts.join(" ")
            }
        })
        .unwrap_or_else(|| "--".to_string());

    let session_mode = read_trimmed(&cfg.session_mode_file)
        .filter(|s| !s.is_empty())
        .or_else(|| read_trimmed("/etc/linuxbox/default-mode").filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "linuxtv".to_string())
        .to_ascii_lowercase();

    let kodi_alive = port_open(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, 50);
    let mut now_playing = String::new();
    if kodi_alive
        && let Ok(Value::Array(players)) = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Player.GetActivePlayers",
            None,
            350,
        )
        && let Some(pid) = players.first().and_then(|p| p.get("playerid")).and_then(Value::as_i64)
        && let Ok(Value::Object(item_res)) = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Player.GetItem",
            Some(serde_json::json!({"playerid": pid, "properties": ["title", "showtitle"]})),
            350,
        )
        && let Some(item) = item_res.get("item").and_then(Value::as_object)
    {
        let title = item
            .get("title")
            .or_else(|| item.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let show = item
            .get("showtitle")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !show.is_empty() && !title.is_empty() && !title.contains(show) {
            now_playing = format!("{show} - {title}");
        } else {
            now_playing = if !title.is_empty() {
                title.to_string()
            } else {
                show.to_string()
            };
        }
    }

    serde_json::json!({
        "mem_total": mem_total,
        "mem_used": mem_used,
        "mem_avail": mem_avail,
        "swap_total": swap_total,
        "swap_used": swap_used,
        "zram_algo": zram_algo,
        "swappiness": swappiness,
        "uptime": uptime,
        "soc_temp": soc_temp,
        "cma_total_mb": cma_total_mb,
        "cma_free_mb": cma_free_mb,
        "cpu_freq_mhz": cpu_freq_mhz,
        "gpu_freq_mhz": gpu_freq_mhz,
        "gpu_gov": gpu_gov,
        "disk_used_gb": disk_used_gb,
        "disk_total_gb": disk_total_gb,
        "disk_pct": disk_pct,
        "load_avg": load_avg,
        "session_mode": session_mode,
        "kodi_alive": kodi_alive,
        "now_playing": now_playing,
    })
}

fn read_gpu_devfreq() -> (Option<u64>, String) {
    let Ok(entries) = fs::read_dir("/sys/class/devfreq") else {
        return (None, "--".to_string());
    };
    let mut dirs: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            name.contains("gpu")
                || name.contains("mali")
                || name.contains("panfrost")
                || name.contains("v3d")
                || name.contains("kgsl")
        })
        .collect();
    dirs.sort();

    let mut freq_mhz = None;
    let mut gov_out = "--".to_string();
    for dir in dirs {
        if let Some(cur) = read_trimmed(dir.join("cur_freq"))
            && let Ok(hz) = cur.parse::<u64>()
        {
            freq_mhz = Some(hz / 1_000_000);
        }
        if let Some(gov) = read_trimmed(dir.join("governor"))
            && !gov.is_empty()
        {
            gov_out = gov;
        }
        if freq_mhz.is_some() {
            break;
        }
    }
    (freq_mhz, gov_out)
}

fn read_root_disk_usage() -> (f64, f64, i64) {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        let c_root = b"/\0";
        if libc::statvfs(c_root.as_ptr() as *const libc::c_char, &mut st) == 0 && st.f_blocks > 0 {
            let frsize = if st.f_frsize > 0 {
                st.f_frsize as f64
            } else {
                st.f_bsize as f64
            };
            let total_bytes = (st.f_blocks as f64) * frsize;
            let used_bytes = ((st.f_blocks as u64).saturating_sub(st.f_bfree as u64) as f64) * frsize;
            let gib = 1024.0 * 1024.0 * 1024.0;
            let total_gb = ((total_bytes / gib) * 100.0).round() / 100.0;
            let used_gb = ((used_bytes / gib) * 100.0).round() / 100.0;
            let pct = if total_bytes > 0.0 {
                ((used_bytes / total_bytes) * 100.0).round() as i64
            } else {
                0
            };
            return (used_gb, total_gb, pct);
        }
    }
    (0.0, 0.0, 0)
}

fn is_root_uid() -> bool {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::geteuid() == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn parse_form_urlencoded(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(val) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[i + 1..i + 3]), 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        _ => "Error",
    }
}

fn send_text(stream: &mut TcpStream, code: u16, ctype: &str, msg: &str) {
    send_bytes(
        stream,
        code,
        status_reason(code),
        ctype,
        Some(msg.as_bytes()),
        &[],
    );
}

fn send_bytes(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    ctype: &str,
    body: Option<&[u8]>,
    extra_headers: &[(&str, &str)],
) {
    let len = body.map_or(0, <[u8]>::len);
    let mut head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {len}\r\nConnection: close\r\n"
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if let Some(data) = body {
        let _ = stream.write_all(data);
    }
    let _ = stream.flush();
    let _ = Path::new("/").exists();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_head_and_rejects_bad_csrf() {
        let raw = b"POST /api/leds HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nX-CSRF-Token: wrong\r\nContent-Length: 2";
        let (method, _, path, headers, clen) = parse_http_head(raw).unwrap();
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/leds");
        assert_eq!(clen, 2);

        let req = HttpRequest {
            method,
            target: "/api/leds".into(),
            path,
            headers,
            body: b"{}".to_vec(),
        };
        let err = precheck_json_csrf(&req, "expected123").unwrap_err();
        assert_eq!(err.0, 403);
        assert!(err.1.contains("Invalid CSRF token"));

        let ok_req = HttpRequest {
            method: "POST".into(),
            target: "/api/remote".into(),
            path: "/api/remote".into(),
            headers: vec![("X-CSRF-Token".into(), "expected123".into())],
            body: br#"{"action":"up"}"#.to_vec(),
        };
        assert!(precheck_json_csrf(&ok_req, "expected123").is_ok());

        let tele = collect_telemetry(&RuntimeConfig::load());
        let obj = tele.as_object().unwrap();
        for key in [
            "mem_total",
            "mem_used",
            "mem_avail",
            "swap_total",
            "swap_used",
            "zram_algo",
            "swappiness",
            "uptime",
            "soc_temp",
            "cma_total_mb",
            "cma_free_mb",
            "cpu_freq_mhz",
            "gpu_freq_mhz",
            "gpu_gov",
            "disk_used_gb",
            "disk_total_gb",
            "disk_pct",
            "load_avg",
            "session_mode",
            "kodi_alive",
            "now_playing",
        ] {
            assert!(obj.contains_key(key), "Missing telemetry key '{key}'");
        }
    }

    #[test]
    fn decodes_form_and_maps_remote_actions() {
        let form = parse_form_urlencoded("token=abc%20123&op=mode_linuxtv");
        assert_eq!(form.get("token").map(String::as_str), Some("abc 123"));
        assert_eq!(form.get("op").map(String::as_str), Some("mode_linuxtv"));
        assert_eq!(map_kodi_remote_action("up").unwrap().0, "Input.Up");
        assert_eq!(map_kodi_remote_action("mute").unwrap().0, "Application.SetMute");
        assert!(map_kodi_remote_action("bogus").is_none());
    }
}
