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
    #[serde(default)]
    pub audio: AudioSpec,
    #[serde(default)]
    pub display: DisplaySpec,
    #[serde(default)]
    pub performance: PerformanceSpec,
}

fn default_alsa_hdmi_device() -> String {
    crate::defaults::DEFAULTS.hardware.alsa_hdmi_device.clone()
}

fn default_audio_sample_rate() -> u32 {
    crate::defaults::DEFAULTS.hardware.audio_sample_rate
}

fn default_audio_channels() -> u8 {
    crate::defaults::DEFAULTS.hardware.audio_channels
}

/// Hardware audio sink defaults rendered into Kodi/ALSA runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioSpec {
    #[serde(default = "default_alsa_hdmi_device")]
    pub alsa_hdmi_device: String,
    #[serde(default = "default_audio_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_audio_channels")]
    pub channels: u8,
}

impl Default for AudioSpec {
    fn default() -> Self {
        Self {
            alsa_hdmi_device: default_alsa_hdmi_device(),
            sample_rate: default_audio_sample_rate(),
            channels: default_audio_channels(),
        }
    }
}

fn default_kodi_hdmi_profile() -> String {
    crate::defaults::DEFAULTS.hardware.kodi_hdmi_profile.clone()
}

fn default_legacy_capture_max_pclk_khz() -> u32 {
    crate::defaults::DEFAULTS.hardware.legacy_capture_max_pclk_khz
}

fn default_boot_timeout_ds() -> u32 {
    crate::defaults::DEFAULTS.hardware.boot_timeout_ds
}

/// Display pipeline defaults (EDID profile selection, capture ceiling, bootloader menu timeout).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DisplaySpec {
    /// Target HDMI output profile for LinuxTV ("auto" | "1080p60" | "1080p30" | "720p60").
    #[serde(default = "default_kodi_hdmi_profile")]
    pub kodi_hdmi_profile: String,
    /// DTD pixel clock ceiling (kHz) used to identify legacy capture cards lacking 1080p60 DTDs.
    #[serde(default = "default_legacy_capture_max_pclk_khz")]
    pub legacy_capture_max_pclk_khz: u32,
    /// Extlinux menu timeout in deciseconds (10 = 1.0 s).
    #[serde(default = "default_boot_timeout_ds")]
    pub boot_timeout_ds: u32,
}

impl Default for DisplaySpec {
    fn default() -> Self {
        Self {
            kodi_hdmi_profile: default_kodi_hdmi_profile(),
            legacy_capture_max_pclk_khz: default_legacy_capture_max_pclk_khz(),
            boot_timeout_ds: default_boot_timeout_ds(),
        }
    }
}

fn default_cpu_governor() -> String {
    crate::defaults::DEFAULTS.hardware.cpu_governor.clone()
}

fn default_gpu_governor() -> String {
    crate::defaults::DEFAULTS.hardware.gpu_governor.clone()
}

fn default_gpu_polling_ms() -> u32 {
    crate::defaults::DEFAULTS.hardware.gpu_polling_ms
}

fn default_thermal_warn_high_c() -> u32 {
    crate::defaults::DEFAULTS.hardware.thermal_warn_high_c
}

fn default_thermal_warn_clear_c() -> u32 {
    crate::defaults::DEFAULTS.hardware.thermal_warn_clear_c
}

fn default_kodi_cache_mb() -> u32 {
    crate::defaults::DEFAULTS.hardware.kodi_cache_mb
}

/// Policy mode for hardware interrupt affinity distribution at boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IrqBalanceMode {
    /// Automatically classify IRQs using topology-aware core mapping plus optional board rules.
    #[default]
    Auto,
    /// Apply only explicit `[[performance.irq_rules]]` declared on the board.
    Custom,
    /// Disable LinuxBox IRQ pinning (leave kernel/irqbalance defaults).
    Off,
}

impl IrqBalanceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Custom => "custom",
            Self::Off => "off",
        }
    }
}

/// Optional board-specific IRQ match pattern mapped to a logical class or CPU list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IrqAffinityRule {
    /// POSIX extended regex matched case-insensitively against `/proc/interrupts` lines.
    pub pattern: String,
    /// Target class (`net`, `storage`, `display`, `gpu_vpu`, `usb_dma`, `skip`, `big`, `little`, `last`) or CPU list (`1`, `2-3`, `1,3`).
    pub target: String,
}

/// CPU/GPU governor, thermal hysteresis, IRQ affinity, and streaming buffer defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PerformanceSpec {
    /// Preferred CPUFreq scaling governor (e.g. "schedutil" with "ondemand" fallback).
    #[serde(default = "default_cpu_governor")]
    pub cpu_governor: String,
    /// Preferred Mali devfreq governor (e.g. "simple_ondemand").
    #[serde(default = "default_gpu_governor")]
    pub gpu_governor: String,
    /// Devfreq polling interval in milliseconds (50 ms enables fast burst up to 500 MHz).
    #[serde(default = "default_gpu_polling_ms")]
    pub gpu_polling_ms: u32,
    /// SoC temperature threshold (Celsius) to trigger the warning LED state.
    #[serde(default = "default_thermal_warn_high_c")]
    pub thermal_warn_high_c: u32,
    /// Hysteresis temperature (Celsius) at or below which the thermal warning clears.
    #[serde(default = "default_thermal_warn_clear_c")]
    pub thermal_warn_clear_c: u32,
    /// Kodi read-ahead streaming cache budget in MiB.
    #[serde(default = "default_kodi_cache_mb")]
    pub kodi_cache_mb: u32,
    /// Boot-time IRQ affinity distribution strategy.
    #[serde(default)]
    pub irq_balance_mode: IrqBalanceMode,
    /// Optional ordered per-board IRQ routing overrides.
    #[serde(default)]
    pub irq_rules: Vec<IrqAffinityRule>,
}

impl Default for PerformanceSpec {
    fn default() -> Self {
        Self {
            cpu_governor: default_cpu_governor(),
            gpu_governor: default_gpu_governor(),
            gpu_polling_ms: default_gpu_polling_ms(),
            thermal_warn_high_c: default_thermal_warn_high_c(),
            thermal_warn_clear_c: default_thermal_warn_clear_c(),
            kodi_cache_mb: default_kodi_cache_mb(),
            irq_balance_mode: IrqBalanceMode::default(),
            irq_rules: Vec::new(),
        }
    }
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

impl LedSemanticsSpec {
    pub fn entries(&self) -> [(&'static str, &str); 14] {
        [
            ("booting", &self.booting),
            ("online", &self.online),
            ("busy", &self.busy),
            ("warning", &self.warning),
            ("standby", &self.standby),
            ("shutdown", &self.shutdown),
            ("night", &self.night),
            ("net_eth_idle", &self.net_eth_idle),
            ("net_eth_txrx", &self.net_eth_txrx),
            ("net_wifi_idle", &self.net_wifi_idle),
            ("net_wifi_txrx", &self.net_wifi_txrx),
            ("net_degraded", &self.net_degraded),
            ("net_down", &self.net_down),
            ("net_off", &self.net_off),
        ]
    }

    pub fn set_role(&mut self, role: &str, target: String) -> bool {
        let slot = match role {
            "booting" => &mut self.booting,
            "online" => &mut self.online,
            "busy" => &mut self.busy,
            "warning" => &mut self.warning,
            "standby" => &mut self.standby,
            "shutdown" => &mut self.shutdown,
            "night" => &mut self.night,
            "net_eth_idle" => &mut self.net_eth_idle,
            "net_eth_txrx" => &mut self.net_eth_txrx,
            "net_wifi_idle" => &mut self.net_wifi_idle,
            "net_wifi_txrx" => &mut self.net_wifi_txrx,
            "net_degraded" => &mut self.net_degraded,
            "net_down" => &mut self.net_down,
            "net_off" => &mut self.net_off,
            _ => return false,
        };
        *slot = target;
        true
    }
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

fn default_cma_mb() -> u32 {
    crate::defaults::DEFAULTS.hardware.cma_mb
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BootSpec {
    pub dtb: String,
    pub fallback_dtb: String,
    pub boot_mode: String,
    pub hdmi_mode: String,
    #[serde(default = "default_cma_mb")]
    pub cma_mb: u32,
    pub xorg_driver: XorgDriver,
    pub uart_earlycon: String,
    pub uart_console: String,
    #[serde(default)]
    pub kernel_modules: Vec<String>,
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
    #[serde(default)]
    pub remote: Option<String>,
    pub keymap: String,
    pub protocol: String,
    #[serde(default)]
    pub power_scancodes: Vec<u32>,
    #[serde(default)]
    pub driver_modules: Vec<String>,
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

    pub fn default_window(self) -> LedGroup {
        match self {
            Self::PowerOk | Self::PowerStandby => LedGroup::Power,
            Self::NetLink | Self::NetErr => LedGroup::Net,
        }
    }

    pub fn default_channel(self) -> &'static str {
        match self {
            Self::PowerOk | Self::NetLink => "green",
            Self::PowerStandby | Self::NetErr => "red",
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
    /// Optical window/group this pin belongs to (inferred from `role` if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<LedGroup>,
    /// Physical color channel within the window (e.g. "green", "red"); inferred from `role` if omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Safe electrical drive state to turn this channel off (inferred from `active_low` if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_state: Option<PinDriveState>,
    /// Calibrated default PWM duty cycle (1..=99%) in normal mode (None = 100% continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_duty: Option<u8>,
    /// Calibrated PWM duty cycle (1..=99%) for standby on this pin when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby_duty: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl LedSpec {
    pub fn effective_window(&self) -> LedGroup {
        self.window.unwrap_or_else(|| self.role.default_window())
    }

    pub fn effective_channel(&self) -> &str {
        self.channel
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.role.default_channel())
    }

    pub fn effective_off_state(&self) -> PinDriveState {
        self.off_state.unwrap_or(if self.active_low {
            PinDriveState::High
        } else {
            PinDriveState::Low
        })
    }
}

fn default_trigger() -> String {
    crate::defaults::DEFAULTS.leds.default_trigger.clone()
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
