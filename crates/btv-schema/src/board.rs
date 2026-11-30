use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BoardSpec {
    pub id: String,
    pub name: String,
    pub soc: String,
    pub arch: String,
    pub ram_mb: u32,
    #[serde(default)]
    pub mac_oui: Vec<String>,
    #[serde(default)]
    pub dtb_hints: Vec<String>,
    #[serde(default)]
    pub led_profile_name: String,
    pub storage: StorageSpec,
    pub boot: BootSpec,
    pub wifi: WifiSpec,
    pub memory: BoardMemoryDefaults,
    pub buttons: ButtonSpec,
    pub ir: IrSpec,
    #[serde(default)]
    pub protected_gpios: Vec<GpioPin>,
    #[serde(default)]
    pub leds: Vec<LedSpec>,
    #[serde(default)]
    pub led_states: Vec<LedStatePreset>,
    #[serde(default)]
    pub led_semantics: LedSemanticsSpec,
}

fn sem_booting() -> String { "blink:green".into() }
fn sem_online() -> String { "green".into() }
fn sem_busy() -> String { "lime".into() }
fn sem_warning() -> String { "orange".into() }
fn sem_standby() -> String { "red_weak".into() }
fn sem_shutdown() -> String { "red_strong".into() }
fn sem_night() -> String { "off".into() }
fn sem_net_eth_idle() -> String { "net_green".into() }
fn sem_net_eth_txrx() -> String { "blink:net_green".into() }
fn sem_net_wifi_idle() -> String { "net_lime".into() }
fn sem_net_wifi_txrx() -> String { "blink:net_lime".into() }
fn sem_net_degraded() -> String { "net_orange".into() }
fn sem_net_down() -> String { "net_red_strong".into() }
fn sem_net_off() -> String { "net_off".into() }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedSemanticsSpec {
    #[serde(default = "sem_booting")]
    pub booting: String,
    #[serde(default = "sem_online")]
    pub online: String,
    #[serde(default = "sem_busy")]
    pub busy: String,
    #[serde(default = "sem_warning")]
    pub warning: String,
    #[serde(default = "sem_standby")]
    pub standby: String,
    #[serde(default = "sem_shutdown")]
    pub shutdown: String,
    #[serde(default = "sem_night")]
    pub night: String,
    #[serde(default = "sem_net_eth_idle", alias = "net_idle")]
    pub net_eth_idle: String,
    #[serde(default = "sem_net_eth_txrx", alias = "net_txrx")]
    pub net_eth_txrx: String,
    #[serde(default = "sem_net_wifi_idle")]
    pub net_wifi_idle: String,
    #[serde(default = "sem_net_wifi_txrx")]
    pub net_wifi_txrx: String,
    #[serde(default = "sem_net_degraded")]
    pub net_degraded: String,
    #[serde(default = "sem_net_down")]
    pub net_down: String,
    #[serde(default = "sem_net_off")]
    pub net_off: String,
}

impl Default for LedSemanticsSpec {
    fn default() -> Self {
        Self {
            booting: sem_booting(),
            online: sem_online(),
            busy: sem_busy(),
            warning: sem_warning(),
            standby: sem_standby(),
            shutdown: sem_shutdown(),
            night: sem_night(),
            net_eth_idle: sem_net_eth_idle(),
            net_eth_txrx: sem_net_eth_txrx(),
            net_wifi_idle: sem_net_wifi_idle(),
            net_wifi_txrx: sem_net_wifi_txrx(),
            net_degraded: sem_net_degraded(),
            net_down: sem_net_down(),
            net_off: sem_net_off(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StorageSpec {
    pub kind: String,
    pub overlay: String,
    pub sector_bytes: u32,
    pub lba_idbloader: u64,
    pub lba_uboot_fit: u64,
    pub lba_trust: u64,
    pub lba_boot_part: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BootSpec {
    pub dtb: String,
    pub fallback_dtb: String,
    pub boot_mode: String,
    pub hdmi_mode: String,
    pub xorg_driver: XorgDriver,
    pub uart_earlycon: String,
    pub uart_console: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum XorgDriver {
    Fbdev,
    Modesetting,
}

impl XorgDriver {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fbdev => "fbdev",
            Self::Modesetting => "modesetting",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WifiSpec {
    pub chip: String,
    #[serde(default)]
    pub blacklist_modules: Vec<String>,
    #[serde(default)]
    pub blacklist_cpufreq: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BoardMemoryDefaults {
    pub default_zram_mb: u32,
    pub zram_algo: String,
    pub swappiness: u32,
    #[serde(default = "default_true")]
    pub disable_emmc_swap: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ButtonSpec {
    pub enabled: bool,
    pub saradc_threshold: u32,
    pub short_press_action: String,
    pub long_press_action: String,
    pub maskrom_hold_sec: u32,
    #[serde(default)]
    pub allow_destructive_maskrom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IrSpec {
    pub keymap: String,
    pub protocol: String,
    #[serde(default)]
    pub power_scancodes: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GpioPin {
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedRole {
    PowerOk,
    PowerStandby,
    NetLink,
    NetErr,
}

impl LedRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PowerOk => "power_ok",
            Self::PowerStandby => "power_standby",
            Self::NetLink => "net_link",
            Self::NetErr => "net_err",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedSpec {
    pub role: LedRole,
    pub label: String,
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub active_low: bool,
    #[serde(default = "default_trigger")]
    pub default_trigger: String,
}

fn default_trigger() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinDriveState {
    High,
    Low,
    Hiz,
}

impl PinDriveState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Low => "low",
            Self::Hiz => "hiz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedPinDrive {
    pub chip: String,
    pub line: u32,
    pub state: PinDriveState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duty: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedGroup {
    #[default]
    Power,
    Net,
    All,
}

impl LedGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Net => "net",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedStatePreset {
    pub name: String,
    #[serde(default)]
    pub group: LedGroup,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
    pub pins: Vec<LedPinDrive>,
}
