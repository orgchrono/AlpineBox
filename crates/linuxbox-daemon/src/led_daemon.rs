use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::common::{
    RELOAD_REQUESTED, STOP_REQUESTED, detect_board_soc, is_linuxtv_mode, is_rk322x_soc,
    read_trimmed, take_reload_flag, write_pid_file, RuntimeConfig,
};

const CONF_FILE: &str = "/etc/linuxbox/leds.conf";
const PID_FILE: &str = "/run/linuxbox-led-ctl.pid";
const BOOT_DONE_FILE: &str = "/run/linuxbox_boot_done";
const OPENRC_LOCAL_STARTED: &str = "/run/openrc/started/local";
const LEDS_GPIO_DRIVER_DIR: &str = "/sys/bus/platform/drivers/leds-gpio";
const BOOTING_FAILSAFE_SEC: f64 = 40.0;
const PWM_HZ: f64 = 60.0;
const LED_GAMMA: f64 = 2.0;
const INTENSITY_MIN_PCT: i32 = 5;
const INTENSITY_MAX_PCT: i32 = 100;

#[cfg(target_os = "linux")]
const GPIO_GET_LINEHANDLE_IOCTL: u32 = 0xC16C_B403;
#[cfg(target_os = "linux")]
const GPIOHANDLE_SET_LINE_VALUES_IOCTL: u32 = 0xC040_B409;
#[cfg(target_os = "linux")]
const GPIOHANDLE_REQUEST_INPUT: u32 = 0x01;
#[cfg(target_os = "linux")]
const GPIOHANDLE_REQUEST_OUTPUT: u32 = 0x02;

const VIRTUAL_NET_PREFIXES: &[&str] = &[
    "br-", "docker", "veth", "virbr", "tun", "tap", "wg", "tailscale", "sit", "ip6tnl", "dummy",
];

const SEMANTIC_ROLE_ORDER: &[&str] = &[
    "booting",
    "online",
    "busy",
    "warning",
    "standby",
    "shutdown",
    "night",
    "net_eth_idle",
    "net_eth_txrx",
    "net_wifi_idle",
    "net_wifi_txrx",
    "net_degraded",
    "net_down",
    "net_off",
];

const ROLES: &[&str] = &["power_ok", "power_standby", "net_link", "net_err"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DriveState {
    High,
    Low,
    Hiz,
}

impl DriveState {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "high" => Some(Self::High),
            "low" => Some(Self::Low),
            "hiz" => Some(Self::Hiz),
            _ => None,
        }
    }
}

pub type PinKey = (String, u32);
pub type DriveTarget = (DriveState, Option<u8>);

#[derive(Debug, Clone)]
pub struct LedDef {
    pub label: String,
    pub chip: String,
    pub line: u32,
    pub active_low: bool,
    pub off_state: DriveState,
    pub default_duty: Option<u8>,
    pub standby_duty: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct StatePinEntry {
    pub chip: String,
    pub line: u32,
    pub state: DriveState,
    pub duty: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct StateMeta {
    pub group: String,
}

#[derive(Debug, Clone)]
pub struct LedConfig {
    pub power_mode: String,
    pub net_mode: String,
    pub intensity_pct: i32,
    pub standby_intensity_pct: Option<i32>,
    pub effect: String,
    pub effect_speed: String,
    pub protected: BTreeSet<PinKey>,
    pub critical_pins: BTreeSet<PinKey>,
    pub valid_chips: BTreeSet<String>,
    pub max_lines: u32,
    pub leds: BTreeMap<String, LedDef>,
    pub states: BTreeMap<String, Vec<StatePinEntry>>,
    pub state_meta: BTreeMap<String, StateMeta>,
    pub semantics: BTreeMap<String, String>,
}

pub fn rk322x_critical_bus_pins() -> BTreeSet<PinKey> {
    let mut set = BTreeSet::new();
    for line in 16..=31 {
        set.insert(("gpiochip1".to_string(), line));
    }
    set.insert(("gpiochip1".to_string(), 10));
    set.insert(("gpiochip1".to_string(), 11));
    set.insert(("gpiochip2".to_string(), 7));
    set
}

fn default_semantics() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for (k, v) in [
        ("booting", "blink:green"),
        ("online", "green"),
        ("busy", "lime"),
        ("warning", "orange"),
        ("standby", "red_weak"),
        ("shutdown", "red_strong"),
        ("night", "off"),
        ("net_eth_idle", "net_green"),
        ("net_eth_txrx", "blink:net_green"),
        ("net_wifi_idle", "net_lime"),
        ("net_wifi_txrx", "blink:net_lime"),
        ("net_degraded", "net_orange"),
        ("net_down", "net_red_strong"),
        ("net_off", "net_off"),
    ] {
        m.insert(k.to_string(), v.to_string());
    }
    m
}

fn valid_chips_for_soc(is_rk322x: bool) -> BTreeSet<String> {
    let count = if is_rk322x { 4 } else { 8 };
    (0..count).map(|i| format!("gpiochip{i}")).collect()
}

fn parse_chip_line(spec: &str, valid_chips: &BTreeSet<String>, max_lines: u32) -> Option<PinKey> {
    let (chip_s, line_s) = spec.split_once(':')?;
    let chip = chip_s.trim();
    if !valid_chips.contains(chip) {
        return None;
    }
    let line = line_s.trim().parse::<u32>().ok()?;
    if line >= max_lines {
        return None;
    }
    Some((chip.to_string(), line))
}

fn parse_ini_sections(raw: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut cur = String::new();
    for line_raw in raw.lines() {
        let trimmed = line_raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            cur = trimmed[1..trimmed.len() - 1].trim().to_string();
            out.entry(cur.clone()).or_default();
            continue;
        }
        if !cur.is_empty()
            && let Some((k, v)) = trimmed.split_once('=')
        {
            out.entry(cur.clone())
                .or_default()
                .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    out
}

fn parse_bool(s: Option<&String>) -> bool {
    s.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

pub fn load_led_config(conf_path: &str, soc_override: Option<&str>) -> LedConfig {
    let eff_soc = detect_board_soc(soc_override);
    let rk322x = is_rk322x_soc(Some(&eff_soc));
    let critical_pins = if rk322x {
        rk322x_critical_bus_pins()
    } else {
        BTreeSet::new()
    };
    let valid_chips = valid_chips_for_soc(rk322x);
    let max_lines = if rk322x { 32 } else { 256 };

    let raw = fs::read_to_string(conf_path).unwrap_or_default();
    let secs = parse_ini_sections(&raw);

    let empty_map = BTreeMap::new();
    let global = secs.get("global").unwrap_or(&empty_map);

    let mut protected = BTreeSet::new();
    let def_protected = "gpiochip1:3,gpiochip1:11,gpiochip1:17,gpiochip2:11,gpiochip2:26,gpiochip3:20,gpiochip3:22,gpiochip3:25";
    let raw_pins = secs
        .get("protected")
        .and_then(|m| m.get("pins"))
        .map(String::as_str)
        .unwrap_or(if raw.is_empty() { def_protected } else { "" });
    for tok in raw_pins.split(',') {
        if let Some(pin) = parse_chip_line(tok.trim(), &valid_chips, max_lines) {
            protected.insert(pin);
        }
    }
    let blocked_all: BTreeSet<PinKey> = protected.union(&critical_pins).cloned().collect();

    let mut leds = BTreeMap::new();
    for &role in ROLES {
        let sec_name = format!("led.{role}");
        if let Some(m) = secs.get(&sec_name) {
            let chip = m.get("chip").map(String::as_str).unwrap_or("").trim();
            let line = m
                .get("line")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(u32::MAX);
            let key = (chip.to_string(), line);
            if valid_chips.contains(chip) && line < max_lines && !blocked_all.contains(&key) {
                let active_low = parse_bool(m.get("active_low"));
                let default_off = if active_low {
                    DriveState::High
                } else {
                    DriveState::Low
                };
                let off_state = m
                    .get("off_state")
                    .and_then(|v| DriveState::parse(v))
                    .unwrap_or(default_off);
                let default_duty = m
                    .get("default_duty")
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|&d| (1..=99).contains(&d));
                let standby_duty = m
                    .get("standby_duty")
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|&d| (1..=99).contains(&d));
                let label = m
                    .get("label")
                    .cloned()
                    .unwrap_or_else(|| format!("linuxbox:{role}"));
                leds.insert(
                    role.to_string(),
                    LedDef {
                        label,
                        chip: chip.to_string(),
                        line,
                        active_low,
                        off_state,
                        default_duty,
                        standby_duty,
                    },
                );
            }
        }
    }

    let mut states = BTreeMap::new();
    let mut state_meta = BTreeMap::new();
    for (sec_name, m) in &secs {
        let Some(state_name_raw) = sec_name.strip_prefix("state.") else {
            continue;
        };
        let state_name = state_name_raw.trim();
        if state_name.is_empty() {
            continue;
        }
        let default_group = if state_name == "off" || state_name == "all_off" {
            "all"
        } else if state_name.starts_with("net_") {
            "net"
        } else {
            "power"
        };
        let group = m
            .get("group")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|g| matches!(g.as_str(), "power" | "net" | "all"))
            .unwrap_or_else(|| default_group.to_string());

        let raw_state = m.get("pins").map(String::as_str).unwrap_or("");
        let mut entries = Vec::new();
        let mut seen = BTreeSet::new();
        for item in raw_state.split(',') {
            let item = item.trim();
            let Some((pin_part, st_part)) = item.split_once('=') else {
                continue;
            };
            let Some(pin) = parse_chip_line(pin_part, &valid_chips, max_lines) else {
                continue;
            };
            let st_raw = st_part.trim().to_ascii_lowercase();
            let (st_tok, duty_val) = if let Some((s_str, d_str)) = st_raw.split_once('@') {
                let st = DriveState::parse(s_str);
                let d_num = d_str
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|&d| (1..=99).contains(&d) && st == Some(DriveState::High));
                (st, d_num)
            } else {
                (DriveState::parse(&st_raw), None)
            };
            if let Some(st) = st_tok
                && !blocked_all.contains(&pin)
                && seen.insert(pin.clone())
            {
                entries.push(StatePinEntry {
                    chip: pin.0,
                    line: pin.1,
                    state: st,
                    duty: duty_val,
                });
            }
        }
        if !entries.is_empty() {
            states.insert(state_name.to_string(), entries);
            state_meta.insert(state_name.to_string(), StateMeta { group });
        }
    }

    let mut semantics = default_semantics();
    if let Some(sem_sec) = secs.get("semantics") {
        for &role_key in SEMANTIC_ROLE_ORDER {
            let mut val = sem_sec
                .get(role_key)
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            if val.is_empty() && role_key == "net_eth_idle" {
                val = sem_sec
                    .get("net_idle")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
            } else if val.is_empty() && role_key == "net_eth_txrx" {
                val = sem_sec
                    .get("net_txrx")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
            }
            if !val.is_empty() {
                semantics.insert(role_key.to_string(), val);
            }
        }
        if let Some(ltv) = sem_sec.get("linuxtv")
            && !ltv.trim().is_empty()
        {
            semantics.insert("linuxtv".to_string(), ltv.trim().to_ascii_lowercase());
        }
    }

    let intensity_pct = global
        .get("intensity_pct")
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(100)
        .clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT);
    let standby_intensity_pct = global
        .get("standby_intensity_pct")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map(|v| v.clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT));
    let effect = global
        .get("effect")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|e| {
            matches!(
                e.as_str(),
                "solid" | "breathe" | "heartbeat" | "dual_wave" | "warm_shift" | "candle"
            )
        })
        .unwrap_or_else(|| "solid".to_string());
    let effect_speed = global
        .get("effect_speed")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "slow" | "normal" | "fast"))
        .unwrap_or_else(|| "normal".to_string());

    LedConfig {
        power_mode: global
            .get("power_mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "green_pure".to_string()),
        net_mode: global
            .get("net_mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "activity".to_string()),
        intensity_pct,
        standby_intensity_pct,
        effect,
        effect_speed,
        protected,
        critical_pins,
        valid_chips,
        max_lines,
        leds,
        states,
        state_meta,
        semantics,
    }
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct GpioHandleRequest {
    lineoffsets: [u32; 64],
    flags: u32,
    default_values: [u8; 64],
    consumer_label: [u8; 32],
    lines: u32,
    fd: i32,
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<GpioHandleRequest>() == 364);

#[cfg(target_os = "linux")]
#[repr(C)]
struct GpioHandleData {
    values: [u8; 64],
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<GpioHandleData>() == 64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleDir {
    In,
    Out,
}

pub struct GpioClient {
    protected: BTreeSet<PinKey>,
    critical: BTreeSet<PinKey>,
    valid_chips: BTreeSet<String>,
    max_lines: u32,
    #[cfg(target_os = "linux")]
    handles: HashMap<PinKey, (i32, HandleDir)>,
    #[cfg(not(target_os = "linux"))]
    handles: HashMap<PinKey, (DriveState, HandleDir)>,
}

impl GpioClient {
    pub fn new(cfg: &LedConfig) -> Self {
        let protected = cfg.protected.union(&cfg.critical_pins).cloned().collect();
        Self {
            protected,
            critical: cfg.critical_pins.clone(),
            valid_chips: cfg.valid_chips.clone(),
            max_lines: cfg.max_lines,
            handles: HashMap::new(),
        }
    }

    pub fn update_policy(&mut self, cfg: &LedConfig) {
        self.critical = cfg.critical_pins.clone();
        self.valid_chips = cfg.valid_chips.clone();
        self.max_lines = cfg.max_lines;
        self.protected = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    }

    pub fn is_blocked(&self, key: &PinKey) -> bool {
        self.protected.contains(key)
            || self.critical.contains(key)
            || !self.valid_chips.contains(&key.0)
            || key.1 >= self.max_lines
    }

    pub fn set_state(&mut self, chip: &str, line: u32, state: DriveState) -> bool {
        let key = (chip.to_string(), line);
        if self.is_blocked(&key) {
            return false;
        }

        #[cfg(target_os = "linux")]
        {
            let target_dir = if state == DriveState::Hiz {
                HandleDir::In
            } else {
                HandleDir::Out
            };
            let raw_val = u8::from(state == DriveState::High);
            if let Some(&(hfd, cur_dir)) = self.handles.get(&key) {
                if cur_dir == target_dir {
                    if target_dir == HandleDir::In {
                        return true;
                    }
                    let mut data = GpioHandleData { values: [0u8; 64] };
                    data.values[0] = raw_val;
                    let rc = unsafe {
                        libc::ioctl(hfd, GPIOHANDLE_SET_LINE_VALUES_IOCTL as _, &mut data)
                    };
                    if rc == 0 {
                        return true;
                    }
                }
                self.close_key(&key);
            }

            let dev_c = match std::ffi::CString::new(format!("/dev/{chip}")) {
                Ok(c) => c,
                Err(_) => return false,
            };
            let cfd = unsafe { libc::open(dev_c.as_ptr(), libc::O_RDONLY) };
            if cfd < 0 {
                return false;
            }
            let mut req = GpioHandleRequest {
                lineoffsets: [0u32; 64],
                flags: if target_dir == HandleDir::In {
                    GPIOHANDLE_REQUEST_INPUT
                } else {
                    GPIOHANDLE_REQUEST_OUTPUT
                },
                default_values: [0u8; 64],
                consumer_label: [0u8; 32],
                lines: 1,
                fd: -1,
            };
            req.lineoffsets[0] = line;
            if target_dir == HandleDir::Out {
                req.default_values[0] = raw_val;
            }
            let lbl = b"linuxbox-led\0";
            req.consumer_label[..lbl.len()].copy_from_slice(lbl);

            let rc = unsafe { libc::ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL as _, &mut req) };
            unsafe { libc::close(cfd) };
            if rc == 0 && req.fd > 0 {
                self.handles.insert(key, (req.fd, target_dir));
                return true;
            }
            false
        }

        #[cfg(not(target_os = "linux"))]
        {
            let target_dir = if state == DriveState::Hiz {
                HandleDir::In
            } else {
                HandleDir::Out
            };
            self.handles.insert(key, (state, target_dir));
            true
        }
    }

    pub fn close_key(&mut self, key: &PinKey) {
        if let Some(entry) = self.handles.remove(key) {
            #[cfg(target_os = "linux")]
            unsafe {
                libc::close(entry.0);
            }
            #[cfg(not(target_os = "linux"))]
            let _ = entry;
        }
    }

    pub fn close_all(&mut self) {
        let keys: Vec<PinKey> = self.handles.keys().cloned().collect();
        for k in keys {
            self.close_key(&k);
        }
    }
}

impl Drop for GpioClient {
    fn drop(&mut self) {
        self.close_all();
    }
}

struct PwmShared {
    targets: BTreeMap<PinKey, DriveTarget>,
    dirty: bool,
    stop: bool,
}

struct PwmEngine {
    shared: Arc<(Mutex<PwmShared>, Condvar)>,
    gpio: Arc<Mutex<GpioClient>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl PwmEngine {
    fn start(gpio: Arc<Mutex<GpioClient>>) -> Self {
        let shared = Arc::new((
            Mutex::new(PwmShared {
                targets: BTreeMap::new(),
                dirty: false,
                stop: false,
            }),
            Condvar::new(),
        ));
        let st = Arc::clone(&shared);
        let gp = Arc::clone(&gpio);
        let thread = thread::spawn(move || pwm_worker_loop(st, gp));
        Self {
            shared,
            gpio,
            thread: Some(thread),
        }
    }

    fn set_targets(&self, desired: BTreeMap<PinKey, DriveTarget>) {
        if let Ok(mut guard) = self.shared.0.lock() {
            if guard.targets == desired && !guard.dirty {
                return;
            }
            guard.targets = desired;
            guard.dirty = true;
            self.shared.1.notify_all();
        }
    }

    fn stop(&mut self) {
        if let Ok(mut guard) = self.shared.0.lock() {
            guard.stop = true;
            self.shared.1.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if let Ok(mut g) = self.gpio.lock() {
            g.close_all();
        }
    }
}

fn pwm_worker_loop(
    shared: Arc<(Mutex<PwmShared>, Condvar)>,
    gpio: Arc<Mutex<GpioClient>>,
) {
    let period_ns = ((1_000_000_000.0 / PWM_HZ).round() as u64).max(1_000_000);
    let mut cur_targets: BTreeMap<PinKey, DriveTarget> = BTreeMap::new();
    let mut active_pwm: Vec<(PinKey, u8)> = Vec::new();

    loop {
        let mut must_stop = false;
        let mut updated = false;
        if let Ok(mut guard) = shared.0.lock() {
            while !guard.stop && !guard.dirty && active_pwm.is_empty() {
                guard = match shared.1.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            must_stop = guard.stop;
            if guard.dirty {
                cur_targets = guard.targets.clone();
                guard.dirty = false;
                updated = true;
            }
        }
        if must_stop {
            return;
        }

        if updated {
            let mut next_pwm = Vec::new();
            if let Ok(mut g) = gpio.lock() {
                let existing: Vec<PinKey> = g.handles.keys().cloned().collect();
                for k in existing {
                    if !cur_targets.contains_key(&k) {
                        g.close_key(&k);
                    }
                }
                for (key, &(st, duty)) in &cur_targets {
                    if let Some(d) = duty
                        && st == DriveState::High
                    {
                        next_pwm.push((key.clone(), d));
                        let _ = g.set_state(&key.0, key.1, DriveState::Low);
                    } else {
                        let _ = g.set_state(&key.0, key.1, st);
                    }
                }
            }
            next_pwm.sort_by_key(|a| a.1);
            active_pwm = next_pwm;
            if active_pwm.is_empty() {
                continue;
            }
        }

        // Group sorted PWM pins by equal duty percentage
        let mut stages: Vec<(u64, Vec<PinKey>)> = Vec::new();
        for (pin, duty) in &active_pwm {
            let off_ns = (u128::from(period_ns) * u128::from(*duty) / 100) as u64;
            if let Some(last) = stages.last_mut()
                && last.0 == off_ns
            {
                last.1.push(pin.clone());
            } else {
                stages.push((off_ns, vec![pin.clone()]));
            }
        }

        if let Ok(mut g) = gpio.lock() {
            for (pin, _) in &active_pwm {
                let _ = g.set_state(&pin.0, pin.1, DriveState::High);
            }
        }
        let mut elapsed_ns = 0u64;
        for (edge_ns, pins) in stages {
            if edge_ns > elapsed_ns {
                thread::sleep(Duration::from_nanos(edge_ns - elapsed_ns));
                elapsed_ns = edge_ns;
            }
            if let Ok(guard) = shared.0.lock()
                && (guard.dirty || guard.stop)
            {
                break;
            }
            if let Ok(mut g) = gpio.lock() {
                for pin in &pins {
                    let _ = g.set_state(&pin.0, pin.1, DriveState::Low);
                }
            }
        }
        if period_ns > elapsed_ns {
            thread::sleep(Duration::from_nanos(period_ns - elapsed_ns));
        }
    }
}

pub fn run(cfg: &RuntimeConfig) -> i32 {
    write_pid_file(PID_FILE);

    let mut led_cfg = load_led_config(CONF_FILE, Some(&cfg.board_soc));
    let mut conf_sig = file_stat_sig(CONF_FILE);

    release_kernel_gpio_leds();

    let gpio = Arc::new(Mutex::new(GpioClient::new(&led_cfg)));
    if let Ok(mut g) = gpio.lock() {
        for role in ["net_link", "net_err"] {
            if let Some(nled) = led_cfg.leds.get(role)
                && !sysfs_led_exists(&nled.label)
            {
                let _ = g.set_state(&nled.chip, nled.line, nled.off_state);
            }
        }
    }

    let mut pwm = PwmEngine::start(Arc::clone(&gpio));

    let mut blink_phase = true;
    let start_instant = Instant::now();
    let mut last_blink = start_instant;
    let mut loop_count = 0u64;
    let mut booting_since: Option<Instant> = None;
    let mut last_snap_sig: Option<String> = None;

    let mut ifaces = read_net_ifaces();
    let mut prev_iface_sig = iface_sig(&ifaces);
    let mut ipv4_ifaces = read_ifaces_with_ipv4();
    let mut route_ifaces = read_default_route_ifaces();
    let mut health = evaluate_net_health(&ifaces, ipv4_ifaces.as_ref(), route_ifaces.as_deref());
    let mut last_active_iface = health.active_iface.clone();
    let mut last_active_bytes = health.active_bytes;
    let mut temp_mc = read_soc_temp_mc();
    let mut thermal_warn = temp_mc.is_some_and(|t| t >= cfg.thermal_warn_high_mc);

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        let reload_now = take_reload_flag();
        let cur_sig = file_stat_sig(CONF_FILE);
        if reload_now || cur_sig != conf_sig {
            conf_sig = cur_sig;
            led_cfg = load_led_config(CONF_FILE, Some(&cfg.board_soc));
            if let Ok(mut g) = gpio.lock() {
                g.update_policy(&led_cfg);
            }
            last_snap_sig = None;
        }

        ifaces = read_net_ifaces();
        let cur_iface_sig = iface_sig(&ifaces);
        if cur_iface_sig != prev_iface_sig || loop_count.is_multiple_of(20) {
            ipv4_ifaces = read_ifaces_with_ipv4();
            route_ifaces = read_default_route_ifaces();
            prev_iface_sig = cur_iface_sig;
            temp_mc = read_soc_temp_mc();
            if let Some(t) = temp_mc {
                if t >= cfg.thermal_warn_high_mc {
                    thermal_warn = true;
                } else if t <= cfg.thermal_warn_clear_mc {
                    thermal_warn = false;
                }
            }
        }
        loop_count += 1;

        health = evaluate_net_health(&ifaces, ipv4_ifaces.as_ref(), route_ifaces.as_deref());
        let txrx_active = !health.active_iface.is_empty()
            && health.active_iface == last_active_iface
            && health.active_bytes.abs_diff(last_active_bytes) > 1024;
        last_active_iface = health.active_iface.clone();
        last_active_bytes = health.active_bytes;

        let mut cur_mode = read_trimmed(&cfg.power_state_file)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "wake".to_string())
            .to_ascii_lowercase();
        if cur_mode == "booting" {
            let since = *booting_since.get_or_insert_with(Instant::now);
            let elapsed = since.elapsed().as_secs_f64();
            if !Path::new(BOOT_DONE_FILE).exists()
                && (Path::new(OPENRC_LOCAL_STARTED).exists() || elapsed >= BOOTING_FAILSAFE_SEC)
            {
                let _ = fs::write(BOOT_DONE_FILE, b"1\n");
                let _ = fs::write(&cfg.power_state_file, b"wake\n");
                cur_mode = "wake".to_string();
                booting_since = None;
            }
        } else {
            booting_since = None;
        }

        let linuxtv_active = is_linuxtv_mode(&cfg.session_mode_file);
        let eff = effective_effect(&led_cfg);
        let animated = eff != "solid" && (cur_mode == "wake" || cur_mode == "online") && !thermal_warn;
        let now_inst = Instant::now();

        if animated {
            last_snap_sig = None;
            let targets = build_snapshot_targets(
                &led_cfg,
                &cur_mode,
                blink_phase,
                &health,
                !linuxtv_active && txrx_active,
                thermal_warn,
                linuxtv_active,
                Some(now_inst.duration_since(start_instant).as_secs_f64()),
            );
            apply_sysfs_fallback_if_any(&led_cfg, &targets, &health);
            pwm.set_targets(gpio_only_targets(&led_cfg, targets));
            sleep_interruptible(80);
        } else {
            let txrx_eff = !linuxtv_active && txrx_active;
            let net_mode = led_cfg.net_mode.as_str();
            let needs_blink = cur_mode == "booting"
                || txrx_eff
                || net_mode == "activity_orange"
                || sem_is_blink(&led_cfg, &cur_mode)
                || ((cur_mode == "wake" || cur_mode == "online")
                    && linuxtv_active
                    && sem_is_blink_linuxtv(&led_cfg));

            let eff_blink = if needs_blink { blink_phase } else { true };
            let snap_sig = format!(
                "{conf_sig:?}|{cur_mode}|{}|{}|{}|{}|{txrx_eff}|{thermal_warn}|{linuxtv_active}|{eff_blink}",
                health.status, health.transport, health.carrier, health.has_ipv4
            );
            if last_snap_sig.as_deref() != Some(&snap_sig) {
                let targets = build_snapshot_targets(
                    &led_cfg,
                    &cur_mode,
                    eff_blink,
                    &health,
                    txrx_eff,
                    thermal_warn,
                    linuxtv_active,
                    None,
                );
                apply_sysfs_fallback_if_any(&led_cfg, &targets, &health);
                pwm.set_targets(gpio_only_targets(&led_cfg, targets));
                last_snap_sig = Some(snap_sig);
            }

            let wait_ms = if txrx_eff {
                180
            } else if cur_mode == "booting" || needs_blink {
                400
            } else {
                900
            };
            if now_inst.duration_since(last_blink).as_secs_f64() >= if txrx_eff { 0.16 } else { 0.45 } {
                blink_phase = !blink_phase;
                last_blink = now_inst;
            }
            sleep_interruptible(wait_ms);
        }
    }

    pwm.stop();
    0
}

fn sleep_interruptible(total_ms: u64) {
    let mut rem = total_ms;
    while rem > 0 {
        if STOP_REQUESTED.load(Ordering::SeqCst) || RELOAD_REQUESTED.load(Ordering::SeqCst) {
            break;
        }
        let step = rem.min(50);
        thread::sleep(Duration::from_millis(step));
        rem -= step;
    }
}

fn file_stat_sig(path: &str) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((mtime, meta.len()))
}

fn sem_is_blink(cfg: &LedConfig, key: &str) -> bool {
    cfg.semantics
        .get(key)
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("blink:"))
}

fn sem_is_blink_linuxtv(cfg: &LedConfig) -> bool {
    cfg.semantics
        .get("linuxtv")
        .or_else(|| cfg.semantics.get("busy"))
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("blink:"))
}

fn sysfs_led_exists(label: &str) -> bool {
    !label.is_empty() && Path::new("/sys/class/leds").join(label).is_dir()
}

fn release_kernel_gpio_leds() {
    if let Ok(entries) = fs::read_dir("/sys/class/leds") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("linuxbox:") || name.starts_with("btv:") {
                return;
            }
        }
    }
    let driver = Path::new(LEDS_GPIO_DRIVER_DIR);
    if driver.join("gpio-leds").exists() && driver.join("unbind").exists() {
        let _ = fs::write(driver.join("unbind"), b"gpio-leds");
        thread::sleep(Duration::from_millis(30));
    }
}

fn gpio_only_targets(
    cfg: &LedConfig,
    targets: BTreeMap<PinKey, DriveTarget>,
) -> BTreeMap<PinKey, DriveTarget> {
    let sysfs_pins: BTreeSet<PinKey> = cfg
        .leds
        .values()
        .filter(|l| sysfs_led_exists(&l.label))
        .map(|l| (l.chip.clone(), l.line))
        .collect();
    if sysfs_pins.is_empty() {
        return targets;
    }
    targets
        .into_iter()
        .filter(|(k, _)| !sysfs_pins.contains(k))
        .collect()
}

fn apply_sysfs_fallback_if_any(
    cfg: &LedConfig,
    targets: &BTreeMap<PinKey, DriveTarget>,
    health: &NetHealth,
) {
    for (role, led) in &cfg.leds {
        if !sysfs_led_exists(&led.label) {
            continue;
        }
        let dir = Path::new("/sys/class/leds").join(&led.label);
        let trig_f = dir.join("trigger");
        let bri_f = dir.join("brightness");
        let max_b = read_trimmed(dir.join("max_brightness"))
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(1)
            .max(1);
        if role == "net_link"
            && cfg.net_mode == "activity"
            && health.status == "ok"
            && !health.active_iface.is_empty()
            && let Ok(avail) = fs::read_to_string(&trig_f)
            && avail.contains("netdev")
        {
            let _ = fs::write(&trig_f, b"netdev");
            let _ = fs::write(dir.join("device_name"), health.active_iface.as_bytes());
            for attr in ["link", "tx", "rx"] {
                let ap = dir.join(attr);
                if ap.exists() {
                    let _ = fs::write(ap, b"1");
                }
            }
            continue;
        }
        let key = (led.chip.clone(), led.line);
        let (st, duty) = targets.get(&key).copied().unwrap_or((led.off_state, None));
        let active = if led.active_low {
            st == DriveState::Low
        } else {
            st == DriveState::High
        };
        let pct = i32::from(duty.unwrap_or(100));
        let val = if active {
            ((f64::from(max_b) * f64::from(pct) / 100.0).round() as i32).max(1)
        } else {
            0
        };
        if trig_f.exists() {
            let _ = fs::write(&trig_f, b"none");
        }
        let _ = fs::write(bri_f, val.to_string().as_bytes());
    }
}

pub fn compute_effective_drive(state: DriveState, base_duty: Option<u8>, intensity_pct: i32) -> DriveTarget {
    if state != DriveState::High {
        return (state, None);
    }
    let pct = intensity_pct.clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT);
    let base = i32::from(base_duty.unwrap_or(100).clamp(1, 100));
    let scale = if pct < INTENSITY_MAX_PCT {
        (f64::from(pct) / 100.0).powf(LED_GAMMA)
    } else {
        1.0
    };
    let eff = (f64::from(base) * scale).round() as i32;
    if eff >= 100 {
        (DriveState::High, None)
    } else {
        (DriveState::High, Some(eff.clamp(1, 99) as u8))
    }
}

fn effective_effect(cfg: &LedConfig) -> String {
    if cfg.effect != "solid" {
        return cfg.effect.clone();
    }
    if cfg.power_mode == "breathe" {
        return "breathe".to_string();
    }
    "solid".to_string()
}

fn scale_pin_target(spec: DriveTarget, scale: f64) -> DriveTarget {
    let (st, duty) = spec;
    if st != DriveState::High {
        return (st, None);
    }
    let base = i32::from(duty.unwrap_or(100));
    let scaled = (f64::from(base) * scale.max(0.0)).round() as i32;
    if scaled >= 100 {
        (DriveState::High, None)
    } else {
        (DriveState::High, Some(scaled.clamp(1, 99) as u8))
    }
}

fn parse_semantic_target(spec: &str) -> (&str, bool) {
    let s = spec.trim();
    if let Some(rest) = s.strip_prefix("blink:") {
        (rest.trim(), true)
    } else {
        (s, false)
    }
}

fn state_group<'a>(cfg: &'a LedConfig, state_name: &str) -> &'a str {
    if let Some(meta) = cfg.state_meta.get(state_name) {
        return &meta.group;
    }
    if state_name == "off" || state_name == "all_off" {
        "all"
    } else if state_name.starts_with("net_") {
        "net"
    } else {
        "power"
    }
}

fn find_state_in(cfg: &LedConfig, groups: &[&str], cands: &[&str]) -> Option<String> {
    for &name in cands {
        if !name.is_empty()
            && cfg.states.contains_key(name)
            && groups.contains(&state_group(cfg, name))
        {
            return Some(name.to_string());
        }
    }
    None
}

fn resolve_power_state(
    cfg: &LedConfig,
    mode: &str,
    blink_phase: bool,
    power_warning: bool,
    linuxtv_active: bool,
) -> Option<String> {
    let groups = ["power", "all"];
    let resolve_target = |target_spec: &str, fallbacks: &[&str]| -> Option<String> {
        let (target, is_blink) = parse_semantic_target(target_spec);
        if is_blink && !blink_phase {
            return find_state_in(cfg, &groups, &["power_off", "off"]);
        }
        let mut cands = Vec::with_capacity(1 + fallbacks.len());
        cands.push(target);
        cands.extend_from_slice(fallbacks);
        find_state_in(cfg, &groups, &cands)
    };

    match mode {
        "booting" => return resolve_target(cfg.semantics.get("booting").map(String::as_str).unwrap_or("blink:green"), &["green"]),
        "busy" => return resolve_target(cfg.semantics.get("busy").map(String::as_str).unwrap_or("lime"), &["lime", "green"]),
        "warning" => return resolve_target(cfg.semantics.get("warning").map(String::as_str).unwrap_or("orange"), &["orange", "lime", "green"]),
        "standby" => return resolve_target(cfg.semantics.get("standby").map(String::as_str).unwrap_or("red_weak"), &["red_weak", "orange", "red_standby", "red_strong", "off"]),
        "shutdown" => return resolve_target(cfg.semantics.get("shutdown").map(String::as_str).unwrap_or("red_strong"), &["red_weak", "power_off", "off"]),
        "night" | "all_off" => return resolve_target(cfg.semantics.get("night").map(String::as_str).unwrap_or("off"), &["off", "power_off"]),
        _ => {}
    }

    if matches!(cfg.power_mode.as_str(), "green_pure" | "online" | "") {
        if power_warning {
            return resolve_target(
                cfg.semantics.get("warning").map(String::as_str).unwrap_or("orange"),
                &["orange", "lime", "green"],
            );
        }
        if linuxtv_active {
            let ltv = cfg
                .semantics
                .get("linuxtv")
                .or_else(|| cfg.semantics.get("busy"))
                .map(String::as_str)
                .unwrap_or("lime");
            return resolve_target(ltv, &["lime", "green"]);
        }
        return resolve_target(
            cfg.semantics.get("online").map(String::as_str).unwrap_or("green"),
            &["green"],
        );
    }

    if let Some(direct) = find_state_in(cfg, &groups, &[&cfg.power_mode]) {
        return Some(direct);
    }
    match cfg.power_mode.as_str() {
        "light_green_mix" | "lime_mix" => find_state_in(cfg, &groups, &["lime"]),
        "red_standby" | "red_intense" => find_state_in(cfg, &groups, &["red_strong"]),
        "off" => find_state_in(cfg, &groups, &["off", "power_off"]),
        _ => None,
    }
}

fn resolve_net_state(
    cfg: &LedConfig,
    blink_phase: bool,
    health: &NetHealth,
    txrx_active: bool,
) -> Option<String> {
    let groups = ["net"];
    if let Some(direct) = find_state_in(cfg, &groups, &[&cfg.net_mode]) {
        return Some(direct);
    }

    match cfg.net_mode.as_str() {
        "off" => {
            let off_t = cfg.semantics.get("net_off").map(String::as_str).unwrap_or("net_off");
            return find_state_in(cfg, &groups, &[off_t, "net_off"]);
        }
        "solid_green" | "solid" => {
            return find_state_in(
                cfg,
                &groups,
                &[if health.carrier { "net_green" } else { "net_off" }, "net_off"],
            );
        }
        "solid_lime" => return find_state_in(cfg, &groups, &["net_lime", "net_green"]),
        "solid_orange" => return find_state_in(cfg, &groups, &["net_orange"]),
        "solid_red_weak" => return find_state_in(cfg, &groups, &["net_red_weak", "net_red_strong"]),
        "solid_red_strong" | "solid_red" => return find_state_in(cfg, &groups, &["net_red_strong", "net_red"]),
        "activity_orange" => {
            if health.carrier {
                return find_state_in(
                    cfg,
                    &groups,
                    &[if blink_phase { "net_orange" } else { "net_off" }, "net_orange"],
                );
            }
            let down_t = cfg.semantics.get("net_down").map(String::as_str).unwrap_or("net_red_strong");
            return find_state_in(cfg, &groups, &[down_t, "net_red_strong", "net_orange"]);
        }
        _ => {}
    }

    if health.status == "down" {
        let (t, _) = parse_semantic_target(
            cfg.semantics.get("net_down").map(String::as_str).unwrap_or("net_red_strong"),
        );
        return find_state_in(cfg, &groups, &[t, "net_red_strong", "net_red", "net_orange", "net_off"]);
    }
    if health.status == "degraded" {
        let (t, _) = parse_semantic_target(
            cfg.semantics.get("net_degraded").map(String::as_str).unwrap_or("net_orange"),
        );
        return find_state_in(cfg, &groups, &[t, "net_orange", "net_green", "net_off"]);
    }
    let net_off = cfg.semantics.get("net_off").map(String::as_str).unwrap_or("net_off");
    if health.transport == "wifi" {
        let (key, fallback) = if txrx_active {
            ("net_wifi_txrx", "blink:net_lime")
        } else {
            ("net_wifi_idle", "net_lime")
        };
        let (t, is_blink) = parse_semantic_target(cfg.semantics.get(key).map(String::as_str).unwrap_or(fallback));
        if is_blink && !blink_phase {
            return find_state_in(cfg, &groups, &[net_off, "net_off"]);
        }
        return find_state_in(cfg, &groups, &[t, "net_lime", "net_green"]);
    }

    let (spec_key, legacy_key, fallback) = if txrx_active {
        ("net_eth_txrx", "net_txrx", "blink:net_green")
    } else {
        ("net_eth_idle", "net_idle", "net_green")
    };
    let spec = cfg
        .semantics
        .get(spec_key)
        .or_else(|| cfg.semantics.get(legacy_key))
        .map(String::as_str)
        .unwrap_or(fallback);
    let (t, is_blink) = parse_semantic_target(spec);
    if is_blink && !blink_phase {
        return find_state_in(cfg, &groups, &[net_off, "net_off"]);
    }
    find_state_in(cfg, &groups, &[t, "net_green"])
}

#[allow(clippy::too_many_arguments)]
pub fn build_snapshot_targets(
    cfg: &LedConfig,
    mode: &str,
    blink_phase: bool,
    health: &NetHealth,
    txrx_active: bool,
    power_warning: bool,
    linuxtv_active: bool,
    effect_phase: Option<f64>,
) -> BTreeMap<PinKey, DriveTarget> {
    let mut pct = cfg.intensity_pct;
    if mode == "standby"
        && let Some(si) = cfg.standby_intensity_pct
    {
        pct = si;
    }

    let state_name = resolve_power_state(cfg, mode, blink_phase, power_warning, linuxtv_active);
    let mut driven = BTreeSet::new();
    let mut targets = BTreeMap::new();

    let emit_role = |targets: &mut BTreeMap<PinKey, DriveTarget>,
                     led: Option<&LedDef>,
                     active: bool,
                     duty_ovr: Option<u8>| {
        let Some(l) = led else { return };
        let st = if active {
            if l.active_low {
                DriveState::Low
            } else {
                DriveState::High
            }
        } else {
            l.off_state
        };
        let duty = if active {
            duty_ovr.or(l.default_duty)
        } else {
            None
        };
        targets.insert(
            (l.chip.clone(), l.line),
            compute_effective_drive(st, duty, pct),
        );
    };

    let early_return = if let Some(ref sname) = state_name
        && let Some(entries) = cfg.states.get(sname)
    {
        for e in entries {
            targets.insert(
                (e.chip.clone(), e.line),
                compute_effective_drive(e.state, e.duty, pct),
            );
            driven.insert((e.chip.clone(), e.line));
        }
        false
    } else if matches!(mode, "standby" | "shutdown")
        || matches!(cfg.power_mode.as_str(), "red_standby" | "red_intense")
    {
        let p_st = cfg.leds.get("power_standby");
        let st_duty = p_st.filter(|_| mode == "standby").and_then(|l| l.standby_duty);
        emit_role(&mut targets, cfg.leds.get("power_ok"), false, None);
        emit_role(&mut targets, p_st, true, st_duty);
        emit_role(&mut targets, cfg.leds.get("net_link"), false, None);
        emit_role(&mut targets, cfg.leds.get("net_err"), false, None);
        true
    } else if matches!(mode, "night" | "all_off") {
        for r in ROLES {
            emit_role(&mut targets, cfg.leds.get(*r), false, None);
        }
        true
    } else if matches!(cfg.power_mode.as_str(), "light_green_mix" | "lime_mix")
        || matches!(mode, "busy" | "warning")
        || (linuxtv_active
            && matches!(mode, "wake" | "online")
            && matches!(cfg.power_mode.as_str(), "green_pure" | "online" | ""))
        || power_warning
    {
        emit_role(&mut targets, cfg.leds.get("power_ok"), true, None);
        emit_role(&mut targets, cfg.leds.get("power_standby"), true, None);
        false
    } else {
        emit_role(
            &mut targets,
            cfg.leds.get("power_ok"),
            if mode == "booting" { blink_phase } else { true },
            None,
        );
        emit_role(&mut targets, cfg.leds.get("power_standby"), false, None);
        false
    };

    if !early_return {
        let is_global_all = state_name
            .as_deref()
            .is_some_and(|s| state_group(cfg, s) == "all");
        if matches!(mode, "booting" | "standby" | "shutdown" | "night" | "all_off")
            || is_global_all
            || matches!(cfg.power_mode.as_str(), "red_standby" | "red_intense")
        {
            let net_off_cfg = cfg.semantics.get("net_off").map(String::as_str).unwrap_or("net_off");
            let (net_off_t, _) = parse_semantic_target(net_off_cfg);
            let off_name = if cfg.states.contains_key(net_off_t) {
                Some(net_off_t)
            } else if cfg.states.contains_key("net_off") {
                Some("net_off")
            } else {
                None
            };
            if let Some(oname) = off_name {
                for e in &cfg.states[oname] {
                    let k = (e.chip.clone(), e.line);
                    if !driven.contains(&k) {
                        targets.insert(k.clone(), compute_effective_drive(e.state, e.duty, pct));
                        driven.insert(k);
                    }
                }
            } else if !is_global_all {
                for r in ["net_link", "net_err"] {
                    if let Some(l) = cfg.leds.get(r) {
                        let k = (l.chip.clone(), l.line);
                        if !driven.contains(&k) {
                            emit_role(&mut targets, Some(l), false, None);
                        }
                    }
                }
            }
        } else if let Some(nname) = resolve_net_state(cfg, blink_phase, health, txrx_active)
            && let Some(entries) = cfg.states.get(&nname)
        {
            for e in entries {
                let k = (e.chip.clone(), e.line);
                if !driven.contains(&k) {
                    targets.insert(k.clone(), compute_effective_drive(e.state, e.duty, pct));
                    driven.insert(k);
                }
            }
        } else {
            let nl = cfg.leds.get("net_link");
            let ne = cfg.leds.get("net_err");
            let nl_free = nl.filter(|l| !driven.contains(&(l.chip.clone(), l.line)));
            let ne_free = ne.filter(|l| !driven.contains(&(l.chip.clone(), l.line)));
            match cfg.net_mode.as_str() {
                "off" => {
                    emit_role(&mut targets, nl_free, false, None);
                    emit_role(&mut targets, ne_free, false, None);
                }
                "solid_red" | "solid_red_strong" | "solid_red_weak" => {
                    emit_role(&mut targets, nl_free, false, None);
                    emit_role(&mut targets, ne_free, true, None);
                }
                "solid_orange" => {
                    emit_role(&mut targets, nl_free, true, None);
                    emit_role(&mut targets, ne_free, true, None);
                }
                "solid_green" | "solid" | "solid_lime" => {
                    emit_role(&mut targets, nl_free, health.carrier, None);
                    emit_role(&mut targets, ne_free, false, None);
                }
                _ => {
                    if health.carrier {
                        if health.status == "degraded"
                            || !health.has_ipv4
                            || cfg.net_mode == "activity_orange"
                        {
                            emit_role(&mut targets, nl_free, true, None);
                            emit_role(
                                &mut targets,
                                ne_free,
                                if health.status == "degraded" || !health.has_ipv4 {
                                    true
                                } else {
                                    blink_phase
                                },
                                None,
                            );
                        } else {
                            emit_role(&mut targets, nl_free, if txrx_active { blink_phase } else { true }, None);
                            emit_role(&mut targets, ne_free, false, None);
                        }
                    } else {
                        emit_role(&mut targets, nl_free, false, None);
                        emit_role(&mut targets, ne_free, true, None);
                    }
                }
            }
        }
    }

    if let Some(phase_sec) = effect_phase
        && (mode == "wake" || mode == "online")
        && !power_warning
    {
        return apply_effect_modulation(cfg, targets, phase_sec);
    }
    targets
}

fn apply_effect_modulation(
    cfg: &LedConfig,
    mut out: BTreeMap<PinKey, DriveTarget>,
    phase_sec: f64,
) -> BTreeMap<PinKey, DriveTarget> {
    let eff = effective_effect(cfg);
    if eff == "solid" {
        return out;
    }
    let blocked: BTreeSet<PinKey> = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    let spd_mult = match cfg.effect_speed.as_str() {
        "slow" => 0.6,
        "fast" => 1.65,
        _ => 1.0,
    };
    let t = phase_sec.max(0.0) * spd_mult;
    let led_key = |role: &str| -> Option<PinKey> {
        let l = cfg.leds.get(role)?;
        let k = (l.chip.clone(), l.line);
        (!blocked.contains(&k)).then_some(k)
    };
    let p_ok = led_key("power_ok");
    let p_st = led_key("power_standby");
    let n_lk = led_key("net_link");
    let n_er = led_key("net_err");
    let power_pins: Vec<PinKey> = [p_ok.clone(), p_st.clone()].into_iter().flatten().collect();
    let net_pins: Vec<PinKey> = [n_lk, n_er].into_iter().flatten().collect();

    match eff.as_str() {
        "breathe" => {
            let scale = 0.12 + 0.88 * 0.5 * (1.0 - (t * 1.8).cos());
            for k in &power_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, scale));
                }
            }
        }
        "heartbeat" => {
            let u = (t % 1.35) / 1.35;
            let e1 = (-((u - 0.12) / 0.045).powi(2)).exp();
            let e2 = 0.78 * (-((u - 0.30) / 0.055).powi(2)).exp();
            let scale = 0.10 + 0.90 * e1.max(e2);
            for k in &power_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, scale));
                }
            }
        }
        "dual_wave" => {
            let c = (t * 2.1).cos();
            let wp = 0.14 + 0.86 * (0.5 + 0.5 * c);
            let wn = 0.14 + 0.86 * (0.5 - 0.5 * c);
            for k in &power_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, wp));
                }
            }
            for k in &net_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, wn));
                }
            }
        }
        "warm_shift" => {
            let max_g = cfg
                .leds
                .get("power_ok")
                .and_then(|l| l.default_duty)
                .unwrap_or(35) as f64;
            let anchors = [(max_g, 0.0), (max_g, 100.0), (12.0, 100.0), (0.0, 100.0)];
            let pos = (t * 0.65) % 4.0;
            let idx = (pos.floor() as usize) % 4;
            let frac = pos - pos.floor();
            let (g0, r0) = anchors[idx];
            let (g1, r1) = anchors[(idx + 1) % 4];
            let g_duty = (g0 + (g1 - g0) * frac).round() as i32;
            let r_duty = (r0 + (r1 - r0) * frac).round() as i32;
            if let Some(k) = p_ok {
                let target = if g_duty <= 0 {
                    (DriveState::Low, None)
                } else {
                    compute_effective_drive(DriveState::High, Some(g_duty.min(99) as u8), cfg.intensity_pct)
                };
                out.insert(k, target);
            }
            if let Some(k) = p_st {
                let target = if r_duty <= 0 {
                    (DriveState::Low, None)
                } else {
                    compute_effective_drive(
                        DriveState::High,
                        if r_duty >= 100 { None } else { Some(r_duty as u8) },
                        cfg.intensity_pct,
                    )
                };
                out.insert(k, target);
            }
        }
        "candle" => {
            let f = (0.5
                + 0.28 * (t * 3.7).sin()
                + 0.14 * (t * 7.9 + 1.1).sin()
                + 0.08 * (t * 13.3 + 2.4).sin())
            .clamp(0.0, 1.0);
            let r_duty = (52.0 + 48.0 * f).round() as i32;
            let g_duty = (2.0 + 12.0 * f.powf(1.4)).round() as i32;
            if let Some(k) = p_st {
                out.insert(
                    k,
                    compute_effective_drive(
                        DriveState::High,
                        if r_duty >= 100 { None } else { Some(r_duty as u8) },
                        cfg.intensity_pct,
                    ),
                );
            }
            if let Some(k) = p_ok {
                let target = if g_duty <= 0 {
                    (DriveState::Low, None)
                } else {
                    compute_effective_drive(DriveState::High, Some(g_duty.min(99) as u8), cfg.intensity_pct)
                };
                out.insert(k, target);
            }
        }
        _ => {}
    }
    out
}

#[derive(Debug, Clone)]
struct NetIfaceInfo {
    kind: String,
    carrier: bool,
    operstate: String,
    bytes: u64,
}

#[derive(Debug, Clone)]
pub struct NetHealth {
    pub status: String,
    pub transport: String,
    pub active_iface: String,
    pub carrier: bool,
    pub has_ipv4: bool,
    pub active_bytes: u64,
}

fn classify_net_iface(name: &str, sys_net: &Path) -> Option<&'static str> {
    if name.is_empty()
        || name == "lo"
        || VIRTUAL_NET_PREFIXES.iter().any(|p| name.starts_with(p))
    {
        return None;
    }
    let dir = sys_net.join(name);
    if dir.join("wireless").is_dir()
        || dir.join("phy80211").exists()
        || ["wlan", "wlp", "wlx"].iter().any(|p| name.starts_with(p))
    {
        return Some("wifi");
    }
    if ["eth", "end", "enp", "eno", "ens", "enx", "usb"]
        .iter()
        .any(|p| name.starts_with(p))
        || dir.join("device").exists()
    {
        return Some("wired");
    }
    None
}

fn read_net_ifaces() -> BTreeMap<String, NetIfaceInfo> {
    let mut out = BTreeMap::new();
    let sys_net = Path::new("/sys/class/net");
    let Ok(entries) = fs::read_dir(sys_net) else {
        return out;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();

    for name in names {
        let Some(kind) = classify_net_iface(&name, sys_net) else {
            continue;
        };
        let dir = sys_net.join(&name);
        let carrier = read_trimmed(dir.join("carrier")).is_some_and(|v| v == "1");
        let operstate = read_trimmed(dir.join("operstate"))
            .unwrap_or_else(|| "unknown".to_string())
            .to_ascii_lowercase();
        let rx = read_trimmed(dir.join("statistics/rx_bytes"))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let tx = read_trimmed(dir.join("statistics/tx_bytes"))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        out.insert(
            name,
            NetIfaceInfo {
                kind: kind.to_string(),
                carrier,
                operstate,
                bytes: rx.saturating_add(tx),
            },
        );
    }
    out
}

fn iface_sig(ifaces: &BTreeMap<String, NetIfaceInfo>) -> Vec<(String, bool, String)> {
    ifaces
        .iter()
        .map(|(k, v)| (k.clone(), v.carrier, v.operstate.clone()))
        .collect()
}

fn read_ifaces_with_ipv4() -> Option<BTreeSet<String>> {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = fs::read_dir("/sys/class/net") else {
            return None;
        };
        let sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
        if sock < 0 {
            return None;
        }
        let mut ok_ifaces = BTreeSet::new();
        for entry in entries.flatten() {
            let Ok(ifname) = entry.file_name().into_string() else {
                continue;
            };
            if ifname == "lo" || VIRTUAL_NET_PREFIXES.iter().any(|p| ifname.starts_with(p)) {
                continue;
            }
            let mut ifr: libc::ifreq = unsafe { std::mem::zeroed() };
            let bytes = ifname.as_bytes();
            let copy_len = bytes.len().min(ifr.ifr_name.len().saturating_sub(1));
            for i in 0..copy_len {
                ifr.ifr_name[i] = bytes[i] as _;
            }
            let rc = unsafe { libc::ioctl(sock, 0x8915 as _, &mut ifr) };
            if rc == 0 {
                let sa = unsafe { &*(&ifr.ifr_ifru.ifru_addr as *const libc::sockaddr as *const libc::sockaddr_in) };
                let ip = std::net::Ipv4Addr::from(u32::from_be(sa.sin_addr.s_addr));
                let oct = ip.octets();
                if oct[0] != 0 && oct[0] != 127 && !(oct[0] == 169 && oct[1] == 254) {
                    ok_ifaces.insert(ifname);
                }
            }
        }
        unsafe { libc::close(sock) };
        Some(ok_ifaces)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

fn read_default_route_ifaces() -> Option<Vec<String>> {
    let txt = fs::read_to_string("/proc/net/route").ok()?;
    let mut routes: Vec<(u64, usize, String)> = Vec::new();
    for (order_idx, ln) in txt.lines().skip(1).enumerate() {
        let cols: Vec<&str> = ln.split_whitespace().collect();
        if cols.len() < 8 || cols[1] != "00000000" {
            continue;
        }
        let Ok(flags) = u32::from_str_radix(cols[3], 16) else {
            continue;
        };
        let Ok(metric) = cols[6].parse::<u64>() else {
            continue;
        };
        if (flags & 0x1) != 0 {
            routes.push((metric, order_idx, cols[0].to_string()));
        }
    }
    routes.sort();
    let mut ordered = Vec::new();
    for (_, _, name) in routes {
        if !ordered.contains(&name) {
            ordered.push(name);
        }
    }
    Some(ordered)
}

fn evaluate_net_health(
    ifaces: &BTreeMap<String, NetIfaceInfo>,
    ipv4_ifaces: Option<&BTreeSet<String>>,
    routes: Option<&[String]>,
) -> NetHealth {
    let mut healthy: Vec<(usize, u8, String, u64, String)> = Vec::new();
    let mut degraded: Vec<(u8, u8, String, u64, bool, String)> = Vec::new();

    for (name, info) in ifaces {
        let has_ip = ipv4_ifaces.is_none_or(|s| s.contains(name));
        let route_pos = routes.and_then(|rt| rt.iter().position(|r| r == name));
        let has_rt = routes.is_none_or(|rt| !rt.is_empty() && route_pos.is_some());
        let kind_rank = if info.kind == "wired" { 0 } else { 1 };
        if info.carrier && has_ip && has_rt {
            healthy.push((
                route_pos.unwrap_or(0),
                kind_rank,
                name.clone(),
                info.bytes,
                info.kind.clone(),
            ));
        } else if info.carrier || info.operstate == "dormant" {
            degraded.push((
                kind_rank,
                u8::from(!info.carrier),
                name.clone(),
                info.bytes,
                ipv4_ifaces.is_some_and(|s| s.contains(name)),
                info.kind.clone(),
            ));
        }
    }

    if !healthy.is_empty() {
        healthy.sort();
        let (_, _, name, bytes, kind) = &healthy[0];
        return NetHealth {
            status: "ok".to_string(),
            transport: kind.clone(),
            active_iface: name.clone(),
            carrier: true,
            has_ipv4: true,
            active_bytes: *bytes,
        };
    }

    if !degraded.is_empty() {
        degraded.sort();
        let (_, _, name, bytes, has_ip, kind) = &degraded[0];
        return NetHealth {
            status: "degraded".to_string(),
            transport: kind.clone(),
            active_iface: name.clone(),
            carrier: true,
            has_ipv4: *has_ip,
            active_bytes: *bytes,
        };
    }

    NetHealth {
        status: "down".to_string(),
        transport: "none".to_string(),
        active_iface: String::new(),
        carrier: false,
        has_ipv4: false,
        active_bytes: 0,
    }
}

fn read_soc_temp_mc() -> Option<i32> {
    let mut best: Option<i32> = None;
    let Ok(entries) = fs::read_dir("/sys/class/thermal") else {
        return None;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("thermal_zone") {
            continue;
        }
        if let Some(raw) = read_trimmed(entry.path().join("temp"))
            && let Ok(val) = raw.parse::<i32>()
        {
            best = Some(best.map_or(val, |b| b.max(val)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_ini_and_respects_soc_guardrails_and_gamma() {
        let tmp = std::env::temp_dir().join("lb_daemon_leds_test.conf");
        let ini = "\
[global]
preset = night_dim
power_mode = green_pure
net_mode = activity
intensity_pct = 50
standby_intensity_pct = 80
effect = solid
effect_speed = normal

[protected]
pins = gpiochip1:3,gpiochip2:11

[led.power_ok]
chip = gpiochip3
line = 21
active_low = false
default_duty = 40

[led.power_standby]
chip = gpiochip0
line = 1
active_low = false
standby_duty = 60

[state.green]
group = power
pins = gpiochip3:21=high@40,gpiochip0:1=low

[state.red_weak]
group = power
pins = gpiochip3:21=low,gpiochip0:1=high@60

[state.net_green]
group = net
pins = gpiochip2:8=high,gpiochip2:14=low
";
        fs::write(&tmp, ini).unwrap();
        let cfg_rk = load_led_config(tmp.to_str().unwrap(), Some("RK3229"));
        let _ = fs::remove_file(&tmp);

        assert_eq!(cfg_rk.intensity_pct, 50);
        assert!(cfg_rk.critical_pins.contains(&("gpiochip1".into(), 22)));
        let mut gpio_rk = GpioClient::new(&cfg_rk);
        assert!(gpio_rk.is_blocked(&("gpiochip1".into(), 22)));
        assert!(!gpio_rk.set_state("gpiochip1", 22, DriveState::High));

        // Gamma 2.0 dimmer math: 50% -> 0.25 scale -> 40 * 0.25 = 10%
        assert_eq!(
            compute_effective_drive(DriveState::High, Some(40), 50),
            (DriveState::High, Some(10))
        );
        // 80% standby intensity -> 0.64 scale -> 60 * 0.64 = 38
        assert_eq!(
            compute_effective_drive(DriveState::High, Some(60), 80),
            (DriveState::High, Some(38))
        );

        let health = NetHealth {
            status: "ok".into(),
            transport: "wired".into(),
            active_iface: "eth0".into(),
            carrier: true,
            has_ipv4: true,
            active_bytes: 0,
        };
        let targets = build_snapshot_targets(&cfg_rk, "wake", true, &health, false, false, false, None);
        assert_eq!(
            targets.get(&("gpiochip3".into(), 21)).copied(),
            Some((DriveState::High, Some(10)))
        );
        assert_eq!(
            targets.get(&("gpiochip2".into(), 8)).copied(),
            Some((DriveState::High, Some(25)))
        );
    }

    #[test]
    fn non_rk322x_allows_expanded_gpio_banks() {
        let tmp = std::env::temp_dir().join("lb_daemon_s905_test.conf");
        fs::write(&tmp, "[protected]\npins = gpiochip1:3\n").unwrap();
        let cfg_s905 = load_led_config(tmp.to_str().unwrap(), Some("S905X3"));
        let _ = fs::remove_file(&tmp);

        let g = GpioClient::new(&cfg_s905);
        assert!(!g.is_blocked(&("gpiochip1".into(), 22)));
        assert!(!g.is_blocked(&("gpiochip4".into(), 80)));
        assert!(g.is_blocked(&("gpiochip1".into(), 3)));
    }
}
