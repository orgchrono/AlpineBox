use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::Value;

use crate::common::{
    STOP_REQUESTED, atomic_write_file, find_in_path, is_linuxtv_mode, kodi_jsonrpc, parse_int_auto,
    read_trimmed, resolve_user_ids, spawn_as_user, spawn_detached, unix_now_secs, RuntimeConfig,
};

#[cfg(target_os = "linux")]
const LIRC_SET_REC_MODE: u32 = 0x4004_6912;
#[cfg(target_os = "linux")]
const LIRC_MODE_SCANCODE: u32 = 8;
#[cfg(target_os = "linux")]
const EVIOCSKEYCODE_V2: u32 = 0x4028_4504;

const EV_KEY: u16 = 0x01;
const EV_MSC: u16 = 0x04;
const MSC_SCAN: u16 = 0x04;
const LIRC_SCANCODE_FLAG_REPEAT: u16 = 2;

const KEY_ESC: u16 = 1;
const KEY_BACKSPACE: u16 = 14;
const KEY_ENTER: u16 = 28;
const KEY_F1: u16 = 59;
const KEY_F2: u16 = 60;
const KEY_F3: u16 = 61;
const KEY_F4: u16 = 62;
const KEY_F5: u16 = 63;
const KEY_F6: u16 = 64;
const KEY_F12: u16 = 88;
const KEY_HOME: u16 = 102;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;
const KEY_MUTE: u16 = 113;
const KEY_VOLDOWN: u16 = 114;
const KEY_VOLUP: u16 = 115;
const KEY_POWER: u16 = 116;
const KEY_MENU: u16 = 139;
const KEY_SETUP: u16 = 141;
const KEY_SLEEP: u16 = 142;
const KEY_WAKEUP: u16 = 143;
const KEY_BACK: u16 = 158;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_CONFIG: u16 = 171;
const BTN_MOUSE: u16 = 0x110;
const KEY_OK: u16 = 352;
const KEY_TV: u16 = 377;
const KEY_VIDEO: u16 = 393;

const KEY_DEFS: &[(&str, u16)] = &[
    ("KEY_ESC", KEY_ESC),
    ("KEY_1", 2),
    ("KEY_2", 3),
    ("KEY_3", 4),
    ("KEY_4", 5),
    ("KEY_5", 6),
    ("KEY_6", 7),
    ("KEY_7", 8),
    ("KEY_8", 9),
    ("KEY_9", 10),
    ("KEY_0", 11),
    ("KEY_BACKSPACE", KEY_BACKSPACE),
    ("KEY_ENTER", KEY_ENTER),
    ("KEY_F1", KEY_F1),
    ("KEY_F2", KEY_F2),
    ("KEY_F3", KEY_F3),
    ("KEY_F4", KEY_F4),
    ("KEY_F5", KEY_F5),
    ("KEY_F6", KEY_F6),
    ("KEY_F7", 65),
    ("KEY_F8", 66),
    ("KEY_F9", 67),
    ("KEY_F10", 68),
    ("KEY_F11", 87),
    ("KEY_F12", KEY_F12),
    ("KEY_HOME", KEY_HOME),
    ("KEY_UP", KEY_UP),
    ("KEY_LEFT", KEY_LEFT),
    ("KEY_RIGHT", KEY_RIGHT),
    ("KEY_DOWN", KEY_DOWN),
    ("KEY_MUTE", KEY_MUTE),
    ("KEY_VOLUMEDOWN", KEY_VOLDOWN),
    ("KEY_VOLUMEUP", KEY_VOLUP),
    ("KEY_POWER", KEY_POWER),
    ("KEY_STOP", 128),
    ("KEY_MENU", KEY_MENU),
    ("KEY_SETUP", KEY_SETUP),
    ("KEY_SLEEP", KEY_SLEEP),
    ("KEY_WAKEUP", KEY_WAKEUP),
    ("KEY_BACK", KEY_BACK),
    ("KEY_NEXTSONG", 163),
    ("KEY_PLAYPAUSE", KEY_PLAYPAUSE),
    ("KEY_PREVIOUSSONG", 165),
    ("KEY_CONFIG", KEY_CONFIG),
    ("BTN_MOUSE", BTN_MOUSE),
    ("KEY_OK", KEY_OK),
    ("KEY_INFO", 358),
    ("KEY_TV", KEY_TV),
    ("KEY_TEXT", 388),
    ("KEY_VIDEO", KEY_VIDEO),
    ("KEY_CHANNELUP", 402),
    ("KEY_CHANNELDOWN", 403),
];

fn keycode_by_name(name: &str) -> Option<u16> {
    KEY_DEFS
        .iter()
        .find(|&&(k, _)| k == name)
        .map(|&(_, code)| code)
}

pub fn keyname_by_code(code: u16) -> Option<&'static str> {
    KEY_DEFS
        .iter()
        .find(|&&(_, c)| c == code)
        .map(|&(name, _)| name)
}

pub fn normalize_scancode_hex(sc: u64) -> String {
    if sc <= 0x00FF_FFFF {
        format!("0x{sc:06x}")
    } else {
        format!("0x{sc:x}")
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LircScancode {
    pub timestamp: u64,
    pub flags: u16,
    pub rc_proto: u16,
    pub keycode: u32,
    pub scancode: u64,
}

const _: () = assert!(std::mem::size_of::<LircScancode>() == 24);

#[cfg(target_pointer_width = "32")]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawInputEvent {
    pub tv_sec: u32,
    pub tv_usec: u32,
    pub ev_type: u16,
    pub code: u16,
    pub value: i32,
}

#[cfg(target_pointer_width = "64")]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawInputEvent {
    pub tv_sec: i64,
    pub tv_usec: i64,
    pub ev_type: u16,
    pub code: u16,
    pub value: i32,
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<RawInputEvent>() == 16);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<RawInputEvent>() == 24);

#[cfg(target_os = "linux")]
#[repr(C)]
struct InputKeymapEntry {
    flags: u8,
    len: u8,
    index: u16,
    keycode: u32,
    scancode: [u8; 32],
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<InputKeymapEntry>() == 40);

/// Largest read length that is a whole multiple of `packet_sz` and fits in `buf_len`.
/// `/dev/lirc*` rejects reads that are not a multiple of `sizeof(struct lirc_scancode)` with `EINVAL`.
pub fn read_len_for(packet_sz: usize, buf_len: usize) -> usize {
    if packet_sz == 0 {
        return buf_len;
    }
    let whole = (buf_len / packet_sz) * packet_sz;
    if whole == 0 { packet_sz } else { whole }
}

pub fn parse_lirc_packets(data: &[u8], scancode_map: &HashMap<u64, u16>) -> Vec<(u64, u16, i32)> {
    let sz = std::mem::size_of::<LircScancode>();
    let mut events = Vec::new();
    for chunk in data.chunks_exact(sz) {
        let mut pkt: LircScancode = unsafe { std::mem::zeroed() };
        unsafe {
            std::ptr::copy_nonoverlapping(
                chunk.as_ptr(),
                (&raw mut pkt).cast::<u8>(),
                sz,
            );
        }
        let val = if (pkt.flags & LIRC_SCANCODE_FLAG_REPEAT) != 0 {
            2
        } else {
            1
        };
        let code = if pkt.keycode != 0 && pkt.keycode <= u32::from(u16::MAX) {
            pkt.keycode as u16
        } else {
            scancode_map.get(&pkt.scancode).copied().unwrap_or(0)
        };
        events.push((pkt.scancode, code, val));
    }
    events
}

pub fn parse_input_events(data: &[u8]) -> Vec<(u16, u16, i32)> {
    let sz = std::mem::size_of::<RawInputEvent>();
    let mut out = Vec::new();
    for chunk in data.chunks_exact(sz) {
        let mut ev: RawInputEvent = unsafe { std::mem::zeroed() };
        unsafe {
            std::ptr::copy_nonoverlapping(
                chunk.as_ptr(),
                (&raw mut ev).cast::<u8>(),
                sz,
            );
        }
        out.push((ev.ev_type, ev.code, ev.value));
    }
    out
}

pub fn parse_rc_keymap_toml(path: &str) -> Vec<(u64, u16)> {
    let Ok(txt) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut in_scancodes = false;
    for raw in txt.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_scancodes = line == "[protocols.scancodes]";
            continue;
        }
        if !in_scancodes {
            continue;
        }
        let Some((left, right)) = line.split_once('=') else {
            continue;
        };
        let Some(sc) = parse_int_auto(left) else {
            continue;
        };
        let kname = right.trim().trim_matches('"').trim_matches('\'');
        if let Some(code) = keycode_by_name(kname) {
            entries.push((sc, code));
        }
    }
    entries
}

pub struct ActionMaps {
    pub linuxtv: BTreeMap<String, String>,
    pub pcbox: BTreeMap<String, String>,
}

fn default_actions() -> ActionMaps {
    let mut linuxtv = BTreeMap::new();
    for (k, v) in [
        ("KEY_POWER", "power:standby_3tap_poweroff"),
        ("KEY_SLEEP", "power:standby_3tap_poweroff"),
        ("KEY_WAKEUP", "power:standby_3tap_poweroff"),
        ("KEY_F6", "mode:pcbox"),
        ("KEY_TV", "kodi:free_tv"),
        ("KEY_VIDEO", "kodi:search"),
        ("KEY_HOME", "kodi:home"),
        ("KEY_CONFIG", "kodi:accounts"),
        ("KEY_SETUP", "kodi:accounts"),
        ("KEY_MENU", "kodi:context_menu"),
        ("KEY_F1", "kodi:accounts"),
        ("KEY_F2", "kodi:ytfree"),
        ("KEY_F3", "kodi:disney"),
        ("KEY_F4", "led:cycle_preset"),
    ] {
        linuxtv.insert(k.to_string(), v.to_string());
    }
    let mut pcbox = BTreeMap::new();
    for (k, v) in [
        ("KEY_POWER", "power:standby_3tap_poweroff"),
        ("KEY_SLEEP", "power:standby_3tap_poweroff"),
        ("KEY_WAKEUP", "power:standby_3tap_poweroff"),
        ("KEY_F6", "pcbox:toggle_mouse"),
        ("KEY_F12", "pcbox:toggle_mouse"),
        ("KEY_TV", "mode:linuxtv"),
        ("KEY_VIDEO", "mode:linuxtv"),
        ("KEY_HOME", "pcbox:web_hub"),
        ("KEY_CONFIG", "pcbox:settings"),
        ("KEY_SETUP", "pcbox:settings"),
        ("KEY_MENU", "pcbox:app_menu"),
        ("KEY_F1", "pcbox:web_hub"),
        ("KEY_F2", "pcbox:browser"),
        ("KEY_F3", "pcbox:files"),
        ("KEY_F4", "led:cycle_preset"),
    ] {
        pcbox.insert(k.to_string(), v.to_string());
    }
    ActionMaps { linuxtv, pcbox }
}

pub fn load_ir_actions(path: &str) -> ActionMaps {
    let mut out = default_actions();
    let Ok(txt) = fs::read_to_string(path) else {
        return out;
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&txt) else {
        return out;
    };
    if let Some(Value::Object(m)) = root.get("linuxtv") {
        for (k, v) in m {
            if let Some(s) = v.as_str() {
                out.linuxtv.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(Value::Object(m)) = root.get("pcbox") {
        for (k, v) in m {
            if let Some(s) = v.as_str() {
                out.pcbox.insert(k.clone(), s.to_string());
            }
        }
    } else if let Some(Value::Object(m)) = root.get("desktop") {
        for (k, v) in m {
            if let Some(s) = v.as_str() {
                out.pcbox.insert(k.clone(), s.to_string());
            }
        }
    }
    out
}

#[derive(Default)]
struct OverrideBindings {
    global: BTreeMap<String, String>,
    linuxtv: BTreeMap<String, String>,
    pcbox: BTreeMap<String, String>,
    stat_sig: Option<(u128, u64)>,
}

impl OverrideBindings {
    fn maybe_reload(&mut self, path: &str) {
        let sig = fs::metadata(path).ok().map(|m| {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            (mt, m.len())
        });
        if sig == self.stat_sig {
            return;
        }
        self.stat_sig = sig;
        self.global.clear();
        self.linuxtv.clear();
        self.pcbox.clear();
        let Ok(txt) = fs::read_to_string(path) else {
            return;
        };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&txt) else {
            return;
        };
        let Some(Value::Object(bindings)) = root.get("bindings") else {
            return;
        };
        for (scope, dst) in [
            ("global", &mut self.global),
            ("linuxtv", &mut self.linuxtv),
            ("pcbox", &mut self.pcbox),
        ] {
            if let Some(Value::Object(src)) = bindings.get(scope) {
                for (k, v) in src {
                    if let (Some(sc), Some(act)) = (parse_int_auto(k), v.as_str()) {
                        dst.insert(normalize_scancode_hex(sc), act.trim().to_string());
                    }
                }
            }
        }
    }

    fn resolve(&self, sc: u64, mode_key: &str) -> Option<&str> {
        let hex = normalize_scancode_hex(sc);
        let scoped = match mode_key {
            "linuxtv" => self.linuxtv.get(&hex),
            "pcbox" => self.pcbox.get(&hex),
            _ => None,
        };
        scoped
            .or_else(|| self.global.get(&hex))
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
}

struct IrState {
    cfg: RuntimeConfig,
    actions: ActionMaps,
    overrides: OverrideBindings,
    power_scancodes: BTreeSet<u64>,
    mode_toggle_scancodes: BTreeSet<u64>,
    mapped_scancodes: BTreeSet<u64>,
    scancode_to_keycode: HashMap<u64, u16>,
    mouse_mode: bool,
    in_standby: Arc<AtomicBool>,
    power_tap_count: u32,
    last_power_ts: Option<Instant>,
    last_mode_toggle_ts: Option<Instant>,
    last_action_ts: HashMap<String, Instant>,
    history: Vec<Value>,
}

impl IrState {
    fn new(cfg: RuntimeConfig) -> Self {
        let actions = load_ir_actions(&cfg.ir_actions_path);
        let keymap_entries = parse_rc_keymap_toml(&cfg.ir_keymap_path);
        let mut mapped_scancodes = BTreeSet::new();
        let mut scancode_to_keycode = HashMap::new();
        for (sc, code) in keymap_entries {
            mapped_scancodes.insert(sc);
            scancode_to_keycode.insert(sc, code);
        }
        let power_scancodes = cfg.power_scancodes.iter().copied().collect();
        let mode_toggle_scancodes = cfg.mode_toggle_scancodes.iter().copied().collect();
        let mut overrides = OverrideBindings::default();
        overrides.maybe_reload(&cfg.ir_overrides_path);

        Self {
            cfg,
            actions,
            overrides,
            power_scancodes,
            mode_toggle_scancodes,
            mapped_scancodes,
            scancode_to_keycode,
            mouse_mode: true,
            in_standby: Arc::new(AtomicBool::new(false)),
            power_tap_count: 0,
            last_power_ts: None,
            last_mode_toggle_ts: None,
            last_action_ts: HashMap::new(),
            history: Vec::new(),
        }
    }

    fn record_event(&mut self, sc_opt: Option<u64>, key_name: &str, mode_key: &str, act: &str, disp: &str) {
        let sc_hex = sc_opt.map(|s| format!("0x{s:x}")).unwrap_or_default();
        let ts = (unix_now_secs() * 1000.0).round() / 1000.0;
        self.history.push(serde_json::json!({
            "ts": ts,
            "scancode": sc_hex,
            "key": key_name,
            "mode": mode_key,
            "action": act,
            "disposition": disp,
        }));
        if self.history.len() > 20 {
            let drain_n = self.history.len() - 20;
            self.history.drain(0..drain_n);
        }
        if let Ok(bytes) = serde_json::to_vec(&self.history) {
            let _ = atomic_write_file(&self.cfg.ir_last_events_path, &bytes, 0o644);
        }
    }

    fn is_standby_active(&self) -> bool {
        if Path::new(&self.cfg.standby_hold_file).exists() {
            return true;
        }
        for p in [self.cfg.power_state_file.as_str(), "/run/btv_power_state"] {
            if let Some(txt) = read_trimmed(p) {
                return txt.eq_ignore_ascii_case("standby");
            }
        }
        self.in_standby.load(Ordering::SeqCst)
    }

    fn set_standby_hold(&self, active: bool) {
        if active {
            let _ = atomic_write_file(&self.cfg.standby_hold_file, b"standby\n", 0o644);
        } else if Path::new(&self.cfg.standby_hold_file).exists() {
            let _ = fs::remove_file(&self.cfg.standby_hold_file);
        }
    }

    fn set_hdmi_and_leds(&self, wake_up: bool) {
        self.in_standby.store(!wake_up, Ordering::SeqCst);
        self.set_standby_hold(!wake_up);
        if is_linuxtv_mode(&self.cfg.session_mode_file) {
            if !wake_up {
                if let Ok(Value::Array(players)) = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Player.GetActivePlayers",
                    None,
                    self.cfg.kodi_rpc_timeout_ms,
                ) {
                    for p in players {
                        if let Some(pid) = p.get("playerid").and_then(Value::as_i64) {
                            let _ = kodi_jsonrpc(
                                &self.cfg.kodi_rpc_host,
                                self.cfg.kodi_rpc_port,
                                "Player.PlayPause",
                                Some(serde_json::json!({"playerid": pid, "play": false})),
                                self.cfg.kodi_rpc_timeout_ms,
                            );
                        }
                    }
                }
                let _ = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Application.SetMute",
                    Some(serde_json::json!({"mute": true})),
                    self.cfg.kodi_rpc_timeout_ms,
                );
            } else {
                let _ = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Application.SetMute",
                    Some(serde_json::json!({"mute": false})),
                    self.cfg.kodi_rpc_timeout_ms,
                );
            }
        }

        let status_val = if wake_up { b"detect\n".as_slice() } else { b"off\n".as_slice() };
        let blank_val = if wake_up { b"0\n".as_slice() } else { b"1\n".as_slice() };
        let drm_nodes = glob_hdmi_nodes("status");
        for node in &drm_nodes {
            let _ = fs::write(node, status_val);
        }
        for fb in glob_fb_blank() {
            let _ = fs::write(fb, blank_val);
        }

        spawn_detached(
            &self.cfg.led_ctl_bin,
            &[if wake_up { "--wake" } else { "--standby" }],
        );

        if !wake_up && !drm_nodes.is_empty() {
            let st_flag = Arc::clone(&self.in_standby);
            let cfg_clone = self.cfg.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(1200));
                enforce_drm_hdmi_standby_if_still_active(&cfg_clone, &st_flag);
            });
        }
    }

    fn trigger_poweroff(&self) {
        self.in_standby.store(true, Ordering::SeqCst);
        self.set_standby_hold(false);
        if is_linuxtv_mode(&self.cfg.session_mode_file) {
            let _ = kodi_jsonrpc(
                &self.cfg.kodi_rpc_host,
                self.cfg.kodi_rpc_port,
                "GUI.ShowNotification",
                Some(serde_json::json!({"title": "LinuxBox", "message": "Desligando...", "displaytime": 1500})),
                500,
            );
            let _ = kodi_jsonrpc(
                &self.cfg.kodi_rpc_host,
                self.cfg.kodi_rpc_port,
                "Application.Quit",
                None,
                1000,
            );
        }
        spawn_detached(&self.cfg.led_ctl_bin, &["--shutdown"]);
        spawn_detached("/sbin/poweroff", &[]);
    }

    fn handle_power_button(&mut self) {
        let now = Instant::now();
        if let Some(prev) = self.last_power_ts {
            let elapsed_ms = now.duration_since(prev).as_millis() as u64;
            if elapsed_ms < self.cfg.min_tap_gap_ms {
                return;
            }
            self.power_tap_count = if elapsed_ms < self.cfg.triple_tap_window_ms {
                self.power_tap_count + 1
            } else {
                1
            };
        } else {
            self.power_tap_count = 1;
        }
        self.last_power_ts = Some(now);

        if self.cfg.ir_power_action == "poweroff"
            || (self.cfg.ir_power_action == "standby_3tap_poweroff" && self.power_tap_count >= 3)
        {
            self.trigger_poweroff();
            thread::sleep(Duration::from_secs(5));
            return;
        }

        if self.cfg.ir_power_action == "standby_3tap_poweroff"
            && self.power_tap_count == 2
            && is_linuxtv_mode(&self.cfg.session_mode_file)
        {
            let _ = kodi_jsonrpc(
                &self.cfg.kodi_rpc_host,
                self.cfg.kodi_rpc_port,
                "GUI.ShowNotification",
                Some(serde_json::json!({
                    "title": self.cfg.i18n_ir("title", "LinuxBox"),
                    "message": self.cfg.i18n_ir("power_tap_2_of_3", "Power 2/3 — press 1 more time to shut down"),
                    "displaytime": 2000
                })),
                400,
            );
        }

        let wake = self.is_standby_active();
        self.set_hdmi_and_leds(wake);
    }

    fn handle_mode_switch(&mut self, target_mode: Option<&str>) -> bool {
        let now = Instant::now();
        if let Some(prev) = self.last_mode_toggle_ts
            && (now.duration_since(prev).as_millis() as u64) < self.cfg.mode_switch_debounce_ms
        {
            return false;
        }
        self.last_mode_toggle_ts = Some(now);
        if self.is_standby_active() {
            self.set_hdmi_and_leds(true);
        }
        let target = match target_mode {
            Some("pcbox") | Some("desktop") => "pcbox",
            Some("linuxtv") => "linuxtv",
            _ => {
                if is_linuxtv_mode(&self.cfg.session_mode_file) {
                    "pcbox"
                } else {
                    "linuxtv"
                }
            }
        };
        spawn_detached(&self.cfg.mode_switch_bin, &[target]);
        true
    }

    fn cycle_led_preset(&self) -> String {
        let order = ["standard", "cinema", "stealth", "night_dim"];
        let mut cur = "standard".to_string();
        if let Ok(out) = std::process::Command::new(&self.cfg.led_ctl_bin)
            .arg("--status-json")
            .output()
            && out.status.success()
            && let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&out.stdout)
            && let Some(p) = obj.get("preset").and_then(Value::as_str)
        {
            cur = p.to_string();
        }
        let idx = order.iter().position(|&p| p == cur).map_or(0, |i| (i + 1) % order.len());
        let nxt = order[idx];
        spawn_detached(&self.cfg.led_ctl_bin, &["--preset", nxt]);
        nxt.to_string()
    }

    fn dispatch_kodi_direct(&self, builtin: &str, method: &str, params: Option<Value>, label: &str) {
        if kodi_jsonrpc(
            &self.cfg.kodi_rpc_host,
            self.cfg.kodi_rpc_port,
            method,
            params,
            450,
        )
        .is_ok()
        {
            return;
        }
        queue_kodi_builtin(&self.cfg, builtin, label);
    }

    fn dispatch_semantic_action(&mut self, action: &str, in_ltv: bool) -> String {
        let act = action.trim();
        if act.is_empty() || act == "noop" {
            return "noop".to_string();
        }
        if act.starts_with("power:") {
            self.handle_power_button();
            return "power".to_string();
        }
        if let Some(rest) = act.strip_prefix("mode:") {
            let mode_arg = rest.trim().to_ascii_lowercase();
            let tgt = if mode_arg == "toggle" {
                None
            } else {
                Some(mode_arg.as_str())
            };
            self.handle_mode_switch(tgt);
            return format!("mode:{mode_arg}");
        }
        if self.in_standby.load(Ordering::SeqCst) {
            return "ignored_standby".to_string();
        }

        let now = Instant::now();
        if let Some(prev) = self.last_action_ts.get(act)
            && (now.duration_since(*prev).as_millis() as u64) < self.cfg.action_debounce_ms
        {
            return "debounced".to_string();
        }
        self.last_action_ts.insert(act.to_string(), now);

        if act == "led:cycle_preset" {
            let nxt = self.cycle_led_preset();
            return format!("led:{nxt}");
        }

        if let Some(op_raw) = act.strip_prefix("kodi:")
            && in_ltv
        {
            let op = op_raw.trim().to_ascii_lowercase();
            match op.as_str() {
                "accounts" => self.dispatch_kodi_direct(
                    "RunScript(service.linuxbox.accounts,status)",
                    "Addons.ExecuteAddon",
                    Some(serde_json::json!({"addonid": "service.linuxbox.accounts", "params": ["status"]})),
                    &self.cfg.i18n_ir("accounts_label", "Accounts & QR"),
                ),
                "free_tv" => self.dispatch_kodi_direct(
                    r#"ActivateWindow(10025,"plugin://slyguy.pluto.tv.provider/",return)"#,
                    "GUI.ActivateWindow",
                    Some(serde_json::json!({"window": "videos", "parameters": ["plugin://slyguy.pluto.tv.provider/", "return"]})),
                    &self.cfg.i18n_ir("free_tv_label", "Free Live TV"),
                ),
                "search" | "ytfree" => self.dispatch_kodi_direct(
                    r#"ActivateWindow(10025,"plugin://plugin.video.linuxbox.ytfree/",return)"#,
                    "GUI.ActivateWindow",
                    Some(serde_json::json!({"window": "videos", "parameters": ["plugin://plugin.video.linuxbox.ytfree/", "return"]})),
                    &self.cfg.i18n_ir("ytfree_label", "YouTube Free"),
                ),
                "disney" => self.dispatch_kodi_direct(
                    r#"ActivateWindow(10025,"plugin://slyguy.disney.plus/",return)"#,
                    "GUI.ActivateWindow",
                    Some(serde_json::json!({"window": "videos", "parameters": ["plugin://slyguy.disney.plus/", "return"]})),
                    &self.cfg.i18n_ir("disney_label", "Disney+"),
                ),
                "netflix" => self.dispatch_kodi_direct(
                    "RunScript(service.linuxbox.accounts,open,netflix)",
                    "Addons.ExecuteAddon",
                    Some(serde_json::json!({"addonid": "service.linuxbox.accounts", "params": ["open", "netflix"]})),
                    &self.cfg.i18n_ir("netflix_label", "Netflix"),
                ),
                "quick_menu" => self.dispatch_kodi_direct(
                    "ActivateWindow(ShutdownMenu)",
                    "GUI.ActivateWindow",
                    Some(serde_json::json!({"window": "shutdownmenu"})),
                    &self.cfg.i18n_ir("quick_menu_label", "Quick Menu"),
                ),
                "context_menu" => {
                    let lbl = self.cfg.i18n_ir("quick_menu_label", "Quick Menu");
                    let win_id = kodi_jsonrpc(
                        &self.cfg.kodi_rpc_host,
                        self.cfg.kodi_rpc_port,
                        "GUI.GetProperties",
                        Some(serde_json::json!({"properties": ["currentwindow"]})),
                        450,
                    )
                    .ok()
                    .and_then(|v| v.get("currentwindow").and_then(|c| c.get("id")).and_then(Value::as_i64));
                    if win_id == Some(10000) {
                        self.dispatch_kodi_direct(
                            "ActivateWindow(ShutdownMenu)",
                            "GUI.ActivateWindow",
                            Some(serde_json::json!({"window": "shutdownmenu"})),
                            &lbl,
                        );
                    } else if matches!(win_id, Some(12005 | 12006)) {
                        self.dispatch_kodi_direct(
                            "Action(OSD)",
                            "Input.ExecuteAction",
                            Some(serde_json::json!({"action": "osd"})),
                            &lbl,
                        );
                    } else {
                        self.dispatch_kodi_direct(
                            "Action(ContextMenu)",
                            "Input.ContextMenu",
                            None,
                            &lbl,
                        );
                    }
                }
                "remote_mapper" => self.dispatch_kodi_direct(
                    "RunScript(service.linuxbox.accounts,remote_mapper)",
                    "Addons.ExecuteAddon",
                    Some(serde_json::json!({"addonid": "service.linuxbox.accounts", "params": ["remote_mapper"]})),
                    &self.cfg.i18n_ir("remote_mapper_label", "IR Remote Mapping"),
                ),
                "dev_mode" => self.dispatch_kodi_direct(
                    "RunScript(service.linuxbox.accounts,dev_mode)",
                    "Addons.ExecuteAddon",
                    Some(serde_json::json!({"addonid": "service.linuxbox.accounts", "params": ["dev_mode"]})),
                    &self.cfg.i18n_ir("dev_mode_label", "Developer Mode & Hardware"),
                ),
                "home" => return "native_kodi".to_string(),
                _ => {}
            }
            return format!("kodi:{op}");
        }

        if let Some(op_raw) = act.strip_prefix("pcbox:")
            && !in_ltv
        {
            let op = op_raw.trim().to_ascii_lowercase();
            match op.as_str() {
                "toggle_mouse" => {
                    self.mouse_mode = !self.mouse_mode;
                    return format!("mouse:{}", self.mouse_mode);
                }
                "settings" => {
                    spawn_as_user(&self.cfg.user, &self.cfg.settings_gui_bin, &[]);
                }
                "app_menu" => {
                    spawn_as_user(&self.cfg.user, &self.cfg.app_menu_bin, &[]);
                }
                "web_hub" => {
                    let url = format!("http://{}:{}/", self.cfg.kodi_rpc_host, self.cfg.web_hub_port);
                    spawn_as_user(&self.cfg.user, &self.cfg.open_url_bin, &[&url]);
                }
                "browser" => {
                    spawn_as_user(&self.cfg.user, &self.cfg.open_url_bin, &["https://www.google.com.br"]);
                }
                "files" => {
                    spawn_as_user(&self.cfg.user, "pcmanfm", &[]);
                }
                _ => {}
            }
            return format!("pcbox:{op}");
        }

        "ignored".to_string()
    }

    fn process_key_event(&mut self, sc_opt: Option<u64>, code: u16, val: i32) {
        let kname = if code != 0 {
            keyname_by_code(code)
                .map(str::to_string)
                .unwrap_or_else(|| format!("CODE_{code}"))
        } else if let Some(sc) = sc_opt {
            format!("SC_0x{sc:x}")
        } else {
            "CODE_0".to_string()
        };

        let in_ltv = is_linuxtv_mode(&self.cfg.session_mode_file);
        let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };

        if is_learning_lock_active(&self.cfg.ir_learning_lock_path) {
            if val == 1 {
                self.record_event(sc_opt, &kname, mode_key, "", "learning_paused");
            }
            return;
        }

        self.overrides.maybe_reload(&self.cfg.ir_overrides_path);
        let ovr_act = if val == 1 {
            sc_opt.and_then(|sc| self.overrides.resolve(sc, mode_key).map(str::to_string))
        } else {
            None
        };
        let def_act = if val == 1 && code != 0 {
            let map = if in_ltv {
                &self.actions.linuxtv
            } else {
                &self.actions.pcbox
            };
            map.get(&kname).cloned()
        } else {
            None
        };
        let sem_act = ovr_act.or(def_act);

        if let Some(ref act) = sem_act {
            let disp = self.dispatch_semantic_action(act, in_ltv);
            if val == 1 {
                self.record_event(sc_opt, &kname, mode_key, act, &disp);
            }
            if !matches!(disp.as_str(), "ignored" | "noop" | "native_kodi") {
                return;
            }
        }

        if matches!(code, KEY_POWER | KEY_SLEEP | KEY_WAKEUP) && val == 1 {
            self.handle_power_button();
            self.record_event(sc_opt, &kname, mode_key, "power:fallback", "power");
            return;
        }
        if val == 1 && sem_act.is_none() {
            self.record_event(sc_opt, &kname, mode_key, "", "unmapped_key");
        }
        if self.in_standby.load(Ordering::SeqCst) || in_ltv || code == 0 {
            return;
        }

        match code {
            KEY_VOLUP => {
                adjust_desktop_volume(&self.cfg.user, "up");
                return;
            }
            KEY_VOLDOWN => {
                adjust_desktop_volume(&self.cfg.user, "down");
                return;
            }
            KEY_MUTE if val == 1 => {
                adjust_desktop_volume(&self.cfg.user, "mute");
                return;
            }
            _ => {}
        }

        if !self.mouse_mode {
            return;
        }
        let step = self.cfg.mouse_step_px * if val == 2 { 2 } else { 1 };
        let step_s = step.to_string();
        let neg_step_s = (-step).to_string();
        match code {
            KEY_UP => {
                spawn_as_user(&self.cfg.user, "xdotool", &["mousemove_relative", "--", "0", &neg_step_s]);
            }
            KEY_DOWN => {
                spawn_as_user(&self.cfg.user, "xdotool", &["mousemove_relative", "--", "0", &step_s]);
            }
            KEY_LEFT => {
                spawn_as_user(&self.cfg.user, "xdotool", &["mousemove_relative", "--", &neg_step_s, "0"]);
            }
            KEY_RIGHT => {
                spawn_as_user(&self.cfg.user, "xdotool", &["mousemove_relative", "--", &step_s, "0"]);
            }
            KEY_ENTER | KEY_OK if val == 1 => {
                spawn_as_user(&self.cfg.user, "xdotool", &["click", "1"]);
            }
            KEY_BACK | KEY_ESC if val == 1 => {
                spawn_as_user(&self.cfg.user, "xdotool", &["click", "3"]);
            }
            _ => {}
        }
    }
}

pub fn run(cfg: &RuntimeConfig, extra_args: &[String]) -> i32 {
    if let Some(pos) = extra_args.iter().position(|a| a == "--load-keymap") {
        let km_path = extra_args
            .get(pos + 1)
            .filter(|a| !a.starts_with('-'))
            .map(String::as_str)
            .unwrap_or(&cfg.ir_keymap_path);
        let applied = load_ir_keymap_to_kernel(km_path);
        println!("OK: {applied} scancodes loaded from {km_path}");
        return 0;
    }

    let _ = load_ir_keymap_to_kernel(&cfg.ir_keymap_path);
    let mut state = IrState::new(cfg.clone());

    let btn_cfg = cfg.clone();
    let btn_stop = Arc::new(AtomicBool::new(false));
    let btn_stop_clone = Arc::clone(&btn_stop);
    let btn_handle = thread::spawn(move || monitor_physical_button(&btn_cfg, &btn_stop_clone));

    let rc = run_event_loop(&mut state);

    btn_stop.store(true, Ordering::SeqCst);
    let _ = btn_handle.join();
    rc
}

fn run_event_loop(state: &mut IrState) -> i32 {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(200));
        }
        0
    }

    #[cfg(target_os = "linux")]
    {
        let lirc_sz = std::mem::size_of::<LircScancode>();
        let ev_sz = std::mem::size_of::<RawInputEvent>();
        let mut last_msc: Option<u64> = None;

        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            let lirc_fds = open_lirc_devices();
            let ev_fds = open_input_devices(!lirc_fds.is_empty());
            let total = lirc_fds.len() + ev_fds.len();
            if total == 0 {
                for _ in 0..15 {
                    if STOP_REQUESTED.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                continue;
            }

            let mut pollfds: Vec<libc::pollfd> = Vec::with_capacity(total);
            let mut is_lirc_fd: Vec<bool> = Vec::with_capacity(total);
            for &fd in &lirc_fds {
                pollfds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
                is_lirc_fd.push(true);
            }
            for &fd in &ev_fds {
                pollfds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
                is_lirc_fd.push(false);
            }

            let mut lirc_bufs: HashMap<i32, Vec<u8>> = lirc_fds.iter().map(|&fd| (fd, Vec::new())).collect();
            let mut ev_bufs: HashMap<i32, Vec<u8>> = ev_fds.iter().map(|&fd| (fd, Vec::new())).collect();
            let window_start = Instant::now();

            while !STOP_REQUESTED.load(Ordering::SeqCst)
                && window_start.elapsed() < Duration::from_secs(30)
            {
                for p in &mut pollfds {
                    p.revents = 0;
                }
                let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as _, 2000) };
                if rc <= 0 {
                    continue;
                }

                let mut tmp = [0u8; 512];
                for idx in 0..pollfds.len() {
                    if (pollfds[idx].revents & libc::POLLIN) == 0 {
                        continue;
                    }
                    let fd = pollfds[idx].fd;
                    let packet_sz = if is_lirc_fd[idx] { lirc_sz } else { ev_sz };
                    let want = read_len_for(packet_sz, tmp.len());
                    let n = unsafe { libc::read(fd, tmp.as_mut_ptr() as *mut _, want) };
                    if n <= 0 {
                        continue;
                    }
                    let chunk = &tmp[..n as usize];
                    if is_lirc_fd[idx] {
                        let buf = lirc_bufs.entry(fd).or_default();
                        buf.extend_from_slice(chunk);
                        let usable = (buf.len() / lirc_sz) * lirc_sz;
                        if usable == 0 {
                            continue;
                        }
                        let pkt_bytes: Vec<u8> = buf.drain(0..usable).collect();
                        let packets = parse_lirc_packets(&pkt_bytes, &state.scancode_to_keycode);
                        for (sc, code, val) in packets {
                            if code == 0 {
                                let in_ltv = is_linuxtv_mode(&state.cfg.session_mode_file);
                                let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };
                                if is_learning_lock_active(&state.cfg.ir_learning_lock_path) {
                                    if val == 1 {
                                        state.record_event(
                                            Some(sc),
                                            &format!("SC_0x{sc:x}"),
                                            mode_key,
                                            "",
                                            "learning_paused",
                                        );
                                    }
                                    continue;
                                }
                                state.overrides.maybe_reload(&state.cfg.ir_overrides_path);
                                if val == 1 && state.overrides.resolve(sc, mode_key).is_some() {
                                    state.process_key_event(Some(sc), 0, val);
                                } else if val == 1 {
                                    if state.power_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
                                        state.handle_power_button();
                                        state.record_event(Some(sc), "MSC_POWER", "global", "power:scancode", "power");
                                    } else if state.mode_toggle_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
                                        state.handle_mode_switch(None);
                                        state.record_event(Some(sc), "MSC_MODE", "global", "mode:scancode", "mode");
                                    } else {
                                        state.record_event(Some(sc), &format!("SC_0x{sc:x}"), mode_key, "", "unmapped_scancode");
                                    }
                                }
                                continue;
                            }
                            state.process_key_event(Some(sc), code, val);
                        }
                    } else {
                        let buf = ev_bufs.entry(fd).or_default();
                        buf.extend_from_slice(chunk);
                        let usable = (buf.len() / ev_sz) * ev_sz;
                        if usable == 0 {
                            continue;
                        }
                        let raw_evs: Vec<u8> = buf.drain(0..usable).collect();
                        for (ev_type, code, val) in parse_input_events(&raw_evs) {
                            if ev_type == EV_MSC && code == MSC_SCAN {
                                let sc = (val as u32) as u64;
                                last_msc = Some(sc);
                                let in_ltv = is_linuxtv_mode(&state.cfg.session_mode_file);
                                let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };
                                if is_learning_lock_active(&state.cfg.ir_learning_lock_path) {
                                    continue;
                                }
                                state.overrides.maybe_reload(&state.cfg.ir_overrides_path);
                                if !state.mapped_scancodes.contains(&sc)
                                    && state.overrides.resolve(sc, mode_key).is_some()
                                {
                                    state.process_key_event(Some(sc), 0, 1);
                                    continue;
                                }
                                if state.power_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
                                    state.handle_power_button();
                                    state.record_event(Some(sc), "MSC_POWER", "global", "power:scancode", "power");
                                    continue;
                                }
                                if state.mode_toggle_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
                                    state.handle_mode_switch(None);
                                    state.record_event(Some(sc), "MSC_MODE", "global", "mode:scancode", "mode");
                                    continue;
                                }
                            }
                            if ev_type != EV_KEY || val == 0 {
                                continue;
                            }
                            state.process_key_event(last_msc, code, val);
                        }
                    }
                }
            }

            for fd in lirc_fds.into_iter().chain(ev_fds) {
                unsafe { libc::close(fd) };
            }
        }
        0
    }
}

fn load_ir_keymap_to_kernel(keymap_path: &str) -> usize {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = keymap_path;
        0
    }

    #[cfg(target_os = "linux")]
    {
        let entries = parse_rc_keymap_toml(keymap_path);
        if entries.is_empty() {
            return 0;
        }
        let mut total_applied = 0usize;
        for ev_path in find_rc_event_devices() {
            let Ok(c_path) = std::ffi::CString::new(ev_path.as_str()) else {
                continue;
            };
            let mut fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR) };
            if fd < 0 {
                fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY) };
            }
            if fd < 0 {
                continue;
            }
            for &(sc, code) in &entries {
                let mut ok = false;
                for sc_len in [8u8, 4u8] {
                    let mut entry = InputKeymapEntry {
                        flags: 0,
                        len: sc_len,
                        index: 0,
                        keycode: u32::from(code),
                        scancode: [0u8; 32],
                    };
                    if sc_len == 4 {
                        entry.scancode[..4].copy_from_slice(&(sc as u32).to_le_bytes());
                    } else {
                        entry.scancode[..8].copy_from_slice(&sc.to_le_bytes());
                    }
                    if unsafe { libc::ioctl(fd, EVIOCSKEYCODE_V2 as _, &mut entry) } == 0 {
                        ok = true;
                        break;
                    }
                }
                if ok {
                    total_applied += 1;
                }
            }
            unsafe { libc::close(fd) };
        }
        if total_applied > 0 {
            let mtime = fs::metadata(keymap_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let stamp = format!("{keymap_path}:{mtime}\n");
            let _ = atomic_write_file("/run/linuxbox-ir-keymap.loaded", stamp.as_bytes(), 0o644);
        }
        total_applied
    }
}

#[cfg(target_os = "linux")]
fn open_lirc_devices() -> Vec<i32> {
    let mut fds = Vec::new();
    let Ok(entries) = fs::read_dir("/dev") else {
        return fds;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("lirc"))
        })
        .collect();
    paths.sort();

    for path in paths {
        let Ok(c_path) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) else {
            continue;
        };
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            continue;
        }
        let mut mode: u32 = LIRC_MODE_SCANCODE;
        if unsafe { libc::ioctl(fd, LIRC_SET_REC_MODE as _, &mut mode) } == 0 {
            fds.push(fd);
        } else {
            unsafe { libc::close(fd) };
        }
    }
    fds
}

#[cfg(target_os = "linux")]
fn open_input_devices(skip_rc: bool) -> Vec<i32> {
    let mut fds = Vec::new();
    let rc_devs: BTreeSet<String> = if skip_rc {
        find_rc_event_devices().into_iter().collect()
    } else {
        BTreeSet::new()
    };
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return fds;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
        })
        .collect();
    paths.sort();

    for path in paths {
        let p_str = path.to_string_lossy().into_owned();
        if rc_devs.contains(&p_str) || !is_ir_or_board_key_device(&path) {
            continue;
        }
        let Ok(c_path) = std::ffi::CString::new(p_str.as_bytes()) else {
            continue;
        };
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd >= 0 {
            fds.push(fd);
        }
    }
    fds
}

fn find_rc_event_devices() -> Vec<String> {
    let mut devs = Vec::new();
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return devs;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
        })
        .collect();
    paths.sort();

    for ev in paths {
        if let Some(ev_name) = ev.file_name().and_then(|n| n.to_str()) {
            let sys_dev = PathBuf::from(format!("/sys/class/input/{ev_name}/device"));
            if has_rc_parent(&sys_dev) {
                devs.push(ev.to_string_lossy().into_owned());
            }
        }
    }
    devs
}

fn has_rc_parent(sys_dev: &Path) -> bool {
    let Ok(real) = fs::canonicalize(sys_dev) else {
        return false;
    };
    if real.to_string_lossy().to_ascii_lowercase().contains("/rc/") {
        return true;
    }
    fs::read_dir(sys_dev).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("rc"))
        })
    })
}

fn is_ir_or_board_key_device(ev_path: &Path) -> bool {
    let Some(ev_name) = ev_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let sys_dev = PathBuf::from(format!("/sys/class/input/{ev_name}/device"));
    if has_rc_parent(&sys_dev) {
        return true;
    }
    let Ok(real) = fs::canonicalize(&sys_dev) else {
        return false;
    };
    if real.to_string_lossy().to_ascii_lowercase().contains("/usb") {
        return false;
    }
    let dev_name = read_trimmed(sys_dev.join("name"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    ["ir", "gpio-keys", "adc-keys", "rockchip", "remote"]
        .iter()
        .any(|tok| dev_name.contains(tok))
}

fn monitor_physical_button(cfg: &RuntimeConfig, stop: &AtomicBool) {
    let mut press_start: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) && !STOP_REQUESTED.load(Ordering::SeqCst) {
        let mut pressed = false;
        if let Ok(entries) = fs::read_dir("/sys/bus/iio/devices") {
            'outer: for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("iio:device") {
                    continue;
                }
                for ch in ["in_voltage0_raw", "in_voltage1_raw"] {
                    if let Some(raw) = read_trimmed(entry.path().join(ch))
                        && let Ok(val) = raw.parse::<i32>()
                        && (0..cfg.saradc_threshold).contains(&val)
                    {
                        pressed = true;
                        break 'outer;
                    }
                }
            }
        }

        if pressed {
            let since = *press_start.get_or_insert_with(Instant::now);
            if since.elapsed().as_secs_f64() >= cfg.maskrom_hold_sec {
                enter_usb_loader_mode(cfg);
                for _ in 0..40 {
                    if stop.load(Ordering::SeqCst) || STOP_REQUESTED.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
        } else if let Some(since) = press_start.take() {
            let held = since.elapsed().as_secs_f64();
            if held >= 0.4 && held < cfg.maskrom_hold_sec {
                restart_desktop_session(cfg);
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn enter_usb_loader_mode(cfg: &RuntimeConfig) {
    if !cfg.allow_destructive_maskrom {
        restart_desktop_session(cfg);
        return;
    }
    spawn_detached(&cfg.led_ctl_bin, &["--standby"]);
    if let Ok(entries) = fs::read_dir("/sys/block") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("mmcblk") {
                continue;
            }
            if read_trimmed(entry.path().join("device/type")).as_deref() == Some("MMC") {
                let dev_node = format!("/dev/{name}");
                if Path::new(&dev_node).exists() {
                    let _ = std::process::Command::new("dd")
                        .args(["if=/dev/zero", &format!("of={dev_node}"), "bs=512", "seek=64", "count=64", "conv=fsync"])
                        .status();
                }
            }
        }
    }
    let _ = std::process::Command::new("sync").status();
    spawn_detached("/sbin/reboot", &["-f"]);
}

fn restart_desktop_session(cfg: &RuntimeConfig) {
    spawn_detached(&cfg.led_ctl_bin, &["--wake"]);
    let _ = std::process::Command::new("/usr/local/bin/hdmi-init").status();
    if is_linuxtv_mode(&cfg.session_mode_file) {
        spawn_detached(&cfg.mode_switch_bin, &["pcbox"]);
        return;
    }
    let _ = std::process::Command::new("killall").arg("tint2").status();
    spawn_as_user(&cfg.user, "tint2", &[]);
}

fn adjust_desktop_volume(username: &str, action: &str) {
    if find_in_path("pactl").is_some() {
        let args: &[&str] = match action {
            "up" => &["set-sink-volume", "@DEFAULT_SINK@", "+5%"],
            "down" => &["set-sink-volume", "@DEFAULT_SINK@", "-5%"],
            "mute" => &["set-sink-mute", "@DEFAULT_SINK@", "toggle"],
            _ => return,
        };
        spawn_as_user(username, "pactl", args);
    } else if find_in_path("amixer").is_some() {
        let args: &[&str] = match action {
            "up" => &["-c", "HDMI", "set", "Master", "5%+"],
            "down" => &["-c", "HDMI", "set", "Master", "5%-"],
            "mute" => &["-c", "HDMI", "sset", "Master", "toggle"],
            _ => return,
        };
        spawn_detached("amixer", args);
    }
}

fn queue_kodi_builtin(cfg: &RuntimeConfig, builtin: &str, label: &str) {
    let target = Path::new(&cfg.kodi_action_file);
    let payload = serde_json::json!({
        "builtins": [builtin],
        "label": label,
        "ts": unix_now_secs(),
    });
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o755));
            let (uid, gid, _) = resolve_user_ids(&cfg.user);
            if unsafe { libc::geteuid() } == 0
                && let Ok(c_p) = std::ffi::CString::new(parent.to_string_lossy().as_bytes())
            {
                unsafe { libc::chown(c_p.as_ptr(), uid, gid) };
            }
        }
    }
    if atomic_write_file(target, &bytes, 0o644).is_ok() {
        #[cfg(target_os = "linux")]
        {
            let (uid, gid, _) = resolve_user_ids(&cfg.user);
            if unsafe { libc::geteuid() } == 0
                && let Ok(c_f) = std::ffi::CString::new(cfg.kodi_action_file.as_bytes())
            {
                unsafe { libc::chown(c_f.as_ptr(), uid, gid) };
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = resolve_user_ids;
    }
}

fn is_learning_lock_active(lock_path: &str) -> bool {
    if lock_path.is_empty() || !Path::new(lock_path).exists() {
        return false;
    }
    if let Ok(meta) = fs::metadata(lock_path)
        && let Ok(mtime) = meta.modified()
        && let Ok(age) = mtime.elapsed()
        && age < Duration::from_secs(30)
    {
        return true;
    }
    let _ = fs::remove_file(lock_path);
    false
}

fn glob_hdmi_nodes(leaf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("card") && name.contains("-HDMI-A-") {
            let p = entry.path().join(leaf);
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

fn glob_fb_blank() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/graphics") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("fb") {
            let p = entry.path().join("blank");
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

fn enforce_drm_hdmi_standby_if_still_active(cfg: &RuntimeConfig, in_standby: &AtomicBool) {
    if !in_standby.load(Ordering::SeqCst) && !Path::new(&cfg.standby_hold_file).exists() {
        return;
    }
    let drm_enabled = glob_hdmi_nodes("enabled")
        .into_iter()
        .any(|p| read_trimmed(p).is_some_and(|v| v.eq_ignore_ascii_case("enabled")));
    if drm_enabled && is_linuxtv_mode(&cfg.session_mode_file) {
        let _ = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Application.Quit",
            None,
            1000,
        );
        thread::sleep(Duration::from_millis(500));
    }
    for st in glob_hdmi_nodes("status") {
        let _ = fs::write(st, b"off\n");
    }
    for fb in glob_fb_blank() {
        let _ = fs::write(fb, b"1\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rc_keymap_and_lirc_and_input_packets() {
        let tmp = std::env::temp_dir().join("lb_daemon_keymap_test.toml");
        fs::write(
            &tmp,
            "[protocols]\nname = \"nec\"\n[protocols.scancodes]\n0x140 = \"KEY_POWER\"\n0x151 = \"KEY_UP\"\n",
        )
        .unwrap();
        let pairs = parse_rc_keymap_toml(tmp.to_str().unwrap());
        let _ = fs::remove_file(&tmp);
        assert_eq!(pairs, vec![(0x140, KEY_POWER), (0x151, KEY_UP)]);

        let map: HashMap<u64, u16> = pairs.into_iter().collect();
        let pkt = LircScancode {
            timestamp: 123456,
            flags: 1, // toggle bit set -> key press (val=1)
            rc_proto: 1,
            keycode: 0,
            scancode: 0x140,
        };
        let mut raw_lirc = vec![0u8; 24];
        unsafe {
            std::ptr::copy_nonoverlapping((&raw const pkt).cast::<u8>(), raw_lirc.as_mut_ptr(), 24);
        }
        assert_eq!(parse_lirc_packets(&raw_lirc, &map), vec![(0x140, KEY_POWER, 1)]);

        let ev = RawInputEvent {
            tv_sec: 1,
            tv_usec: 2,
            ev_type: EV_MSC,
            code: MSC_SCAN,
            value: 0x151,
        };
        let sz = std::mem::size_of::<RawInputEvent>();
        let mut raw_ev = vec![0u8; sz];
        unsafe {
            std::ptr::copy_nonoverlapping((&raw const ev).cast::<u8>(), raw_ev.as_mut_ptr(), sz);
        }
        assert_eq!(parse_input_events(&raw_ev), vec![(EV_MSC, MSC_SCAN, 0x151)]);
    }

    #[test]
    fn lirc_reads_are_whole_packets() {
        let lirc = std::mem::size_of::<LircScancode>();
        for buf in [24usize, 100, 512, 4096] {
            let n = read_len_for(lirc, buf);
            assert_eq!(n % lirc, 0, "read of {n} bytes is not a multiple of {lirc}");
            assert!(n >= lirc);
        }
        assert_eq!(read_len_for(lirc, 512), 504);
        assert_eq!(read_len_for(16, 512), 512);
        assert_eq!(read_len_for(0, 512), 512);
    }

    #[test]
    fn normalizes_scancode_and_overrides() {
        assert_eq!(normalize_scancode_hex(0x40), "0x000040");
        assert_eq!(normalize_scancode_hex(0x40404d), "0x40404d");
        let tmp = std::env::temp_dir().join("lb_daemon_ovr_test.json");
        fs::write(
            &tmp,
            r#"{"bindings":{"linuxtv":{"0x140":"kodi:netflix"},"global":{},"pcbox":{}}}"#,
        )
        .unwrap();
        let mut ovr = OverrideBindings::default();
        ovr.maybe_reload(tmp.to_str().unwrap());
        let _ = fs::remove_file(&tmp);
        assert_eq!(ovr.resolve(0x140, "linuxtv"), Some("kodi:netflix"));
        assert_eq!(ovr.resolve(0x140, "pcbox"), None);
    }

    #[test]
    fn dispatches_semantic_noop_standby_and_home_actions() {
        let mut st = IrState::new(RuntimeConfig::load());
        assert_eq!(st.dispatch_semantic_action("noop", true), "noop");
        assert_eq!(st.dispatch_semantic_action("kodi:home", true), "native_kodi");
        st.in_standby.store(true, Ordering::SeqCst);
        assert_eq!(
            st.dispatch_semantic_action("kodi:netflix", true),
            "ignored_standby"
        );
    }
}
